//! Git на удалённом сервере через уже открытую SSH-сессию.
//!
//! Модуль повторяет подход `sftp.rs`: команды выполняются в той же сессии,
//! ответы — структурированный JSON, а долгие операции поддерживают отмену.
//! Все команды идут с `LC_ALL=C` и `GIT_TERMINAL_PROMPT=0`: сообщения git
//! остаются на английском (по ним классифицируются ошибки), а логин и пароль
//! не пытаются спросить в неинтерактивном канале.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use serde::Serialize;
use tokio_util::sync::CancellationToken;

use crate::errors::{Result, SynexError};
use crate::ssh::SshSession;

/// Переменные окружения перед каждой командой git.
pub const GIT_ENV: &str = "LC_ALL=C GIT_TERMINAL_PROMPT=0";
/// Лимит по умолчанию на одну команду git.
pub const DEFAULT_TIMEOUT: Duration = Duration::from_secs(120);
/// Максимум коммитов в одном ответе `git_log`.
pub const LOG_LIMIT_MAX: u32 = 500;

const FIELD_SEPARATOR: char = '\x1f';
const LOG_FORMAT: &str = "%H%x1f%h%x1f%an%x1f%ae%x1f%aI%x1f%s";
const PULL_LOG_LIMIT: u32 = 100;

// Коды ошибок: они стоят в начале stderr ответа, как у SFTP и Docker.
pub const ERR_NOT_INSTALLED: &str = "git_not_installed";
pub const ERR_PATH_NOT_FOUND: &str = "git_path_not_found";
pub const ERR_NOT_A_REPOSITORY: &str = "git_not_a_repository";
pub const ERR_TIMEOUT: &str = "git_timeout";
pub const ERR_COMMAND_FAILED: &str = "git_command_failed";
pub const ERR_REMOTE_UNAVAILABLE: &str = "git_remote_unavailable";
pub const ERR_LOCAL_CHANGES: &str = "git_local_changes";
pub const ERR_NOT_FAST_FORWARD: &str = "git_not_fast_forward";
pub const ERR_NO_UPSTREAM: &str = "git_no_upstream";
pub const ERR_DETACHED_HEAD: &str = "git_detached_head";
pub const ERR_CONFLICT: &str = "git_conflict";
pub const ERR_NOTHING_TO_COMMIT: &str = "git_nothing_to_commit";
pub const ERR_IDENTITY_UNKNOWN: &str = "git_identity_unknown";
pub const ERR_BRANCH_EXISTS: &str = "git_branch_exists";
pub const ERR_BRANCH_NOT_MERGED: &str = "git_branch_not_merged";
pub const ERR_TAG_EXISTS: &str = "git_tag_exists";
pub const ERR_PUSH_REJECTED: &str = "git_push_rejected";
pub const ERR_NO_COMMITS: &str = "git_no_commits";
pub const ERR_STASH_EMPTY: &str = "git_stash_empty";
pub const ERR_PATH_EXISTS: &str = "git_path_exists";
pub const ERR_REF_NOT_FOUND: &str = "git_ref_not_found";
pub const ERR_INVALID: &str = "git_invalid_argument";
pub const ERR_MESSAGE_REQUIRED: &str = "git_message_required";

/// Один коммит в форме backend (`CommitInfo`).
#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
pub struct GitCommit {
    pub hash: String,
    pub short_hash: String,
    pub author_name: String,
    pub author_email: String,
    pub date: Option<String>,
    pub subject: String,
}

/// Изменённый файл в `git status --porcelain=v2`.
#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
pub struct GitChange {
    pub path: String,
    /// `changed`, `renamed`, `conflict` или `untracked`.
    pub kind: String,
    /// Состояние в индексе: `M`, `A`, `D`, `R`, `C`, `T`, `U`, `.` или `?`.
    pub index: String,
    /// Состояние в рабочей папке.
    pub worktree: String,
    pub orig_path: Option<String>,
}

/// Состояние репозитория. Поля повторяют `RepoStatusInfo` backend.
#[derive(Serialize, Debug, Clone, Default, PartialEq, Eq)]
pub struct GitStatus {
    pub path: String,
    pub head: Option<String>,
    pub branch: Option<String>,
    pub detached: bool,
    pub upstream: Option<String>,
    pub ahead: Option<u32>,
    pub behind: Option<u32>,
    pub clean: bool,
    pub changes: Vec<GitChange>,
    pub last_commit: Option<GitCommit>,
}

/// Ветка из `git branch`.
#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
pub struct GitBranch {
    pub name: String,
    pub current: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub upstream: Option<String>,
}

/// Строка `git remote -v`.
#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
pub struct GitRemote {
    pub name: String,
    pub url: String,
    /// `fetch` или `push`.
    pub kind: String,
}

/// Вывод обычной команды git.
#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
pub struct GitCommandOutput {
    pub exit_code: i32,
    pub stdout: String,
    pub stderr: String,
}

/// Команда, изменившая индекс или рабочую папку: вывод и новое состояние.
#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
pub struct GitActionResult {
    pub output: GitCommandOutput,
    pub status: GitStatus,
}

/// Результат `git pull --ff-only`.
#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
pub struct GitPullResult {
    pub path: String,
    pub before: Option<String>,
    pub after: Option<String>,
    pub updated: bool,
    pub commits: Vec<GitCommit>,
    pub output: String,
}

/// Результат `git clone`.
#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
pub struct GitCloneResult {
    pub url: String,
    pub path: String,
    pub output: GitCommandOutput,
}

/// Результат `git diff --exit-code`: код 1 означает «есть изменения».
#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
pub struct GitDiffResult {
    pub has_changes: bool,
    pub output: GitCommandOutput,
}

/// Команда, выполненная после pull в `git_deploy`.
#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
pub struct GitDeployCommand {
    pub command: String,
    pub exit_code: i32,
    pub stdout: String,
    pub stderr: String,
    pub timed_out: bool,
    pub duration_ms: u64,
}

/// Результат `git_deploy`: pull и необязательная команда в папке репозитория.
#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
pub struct GitDeployResult {
    pub path: String,
    pub ok: bool,
    pub pull: GitPullResult,
    pub command: Option<GitDeployCommand>,
}

pub struct Git<'a> {
    session: &'a mut SshSession,
}

impl<'a> Git<'a> {
    pub fn new(session: &'a mut SshSession) -> Self {
        Self { session }
    }

    /// Состояние репозитория и последний коммит текущей ветки.
    pub async fn status(
        &mut self,
        path: &str,
        cancel: &CancellationToken,
        timeout: Option<Duration>,
    ) -> Result<GitStatus> {
        validate_path(path)?;
        let mut status = self.status_raw(path, cancel, timeout).await?;
        if status.head.is_some() {
            status.last_commit = self
                .log(path, 1, None, cancel, timeout)
                .await?
                .into_iter()
                .next();
        }
        Ok(status)
    }

    /// Последние коммиты текущей ветки или указанного диапазона.
    pub async fn log(
        &mut self,
        path: &str,
        limit: u32,
        revision: Option<&str>,
        cancel: &CancellationToken,
        timeout: Option<Duration>,
    ) -> Result<Vec<GitCommit>> {
        validate_path(path)?;
        let limit = limit.clamp(1, LOG_LIMIT_MAX);
        let mut args = vec![
            "log".to_string(),
            format!("--max-count={limit}"),
            format!("--format={LOG_FORMAT}"),
        ];
        if let Some(revision) = revision.filter(|revision| !revision.is_empty()) {
            validate_arg("revision", revision)?;
            args.push(revision.to_string());
        }
        let command = git_command(path, &args);
        let output = self.run_checked(path, &command, cancel, timeout).await?;
        Ok(parse_log(&output.stdout))
    }

    /// `git diff --exit-code`: есть ли изменения в рабочей папке или индексе.
    #[allow(clippy::too_many_arguments)]
    pub async fn diff(
        &mut self,
        path: &str,
        staged: bool,
        revision: Option<&str>,
        paths: &[String],
        stat: bool,
        cancel: &CancellationToken,
        timeout: Option<Duration>,
    ) -> Result<GitDiffResult> {
        validate_path(path)?;
        let mut args = vec!["diff".to_string(), "--exit-code".to_string()];
        if staged {
            args.push("--staged".to_string());
        }
        if stat {
            args.push("--stat".to_string());
        }
        if let Some(revision) = revision.filter(|revision| !revision.is_empty()) {
            validate_arg("revision", revision)?;
            args.push(revision.to_string());
        }
        if !paths.is_empty() {
            args.push("--".to_string());
            for path in paths {
                validate_arg("path", path)?;
                args.push(path.clone());
            }
        }
        let command = git_command(path, &args);
        let output = self.run(&command, cancel, timeout).await?;
        if output.exit_code > 1 {
            classify(path, &output)?;
        }
        Ok(GitDiffResult {
            has_changes: output.exit_code == 1,
            output,
        })
    }

    /// `git fetch --prune` и свежее состояние репозитория.
    pub async fn fetch(
        &mut self,
        path: &str,
        cancel: &CancellationToken,
        timeout: Option<Duration>,
    ) -> Result<GitStatus> {
        validate_path(path)?;
        let command = git_command(path, &["fetch".to_string(), "--prune".to_string()]);
        self.run_checked(path, &command, cancel, timeout).await?;
        self.status(path, cancel, timeout).await
    }

    /// `git pull --ff-only`: только перемотка вперёд, без merge-коммитов.
    pub async fn pull(
        &mut self,
        path: &str,
        cancel: &CancellationToken,
        timeout: Option<Duration>,
    ) -> Result<GitPullResult> {
        validate_path(path)?;
        let before = self.status_raw(path, cancel, timeout).await?.head;
        let command = git_command(path, &["pull".to_string(), "--ff-only".to_string()]);
        let output = self.run_checked(path, &command, cancel, timeout).await?;
        let after = self.status_raw(path, cancel, timeout).await?.head;
        let updated = before != after;

        let mut commits = Vec::new();
        if let (Some(before_ref), Some(after_ref)) = (before.as_deref(), after.as_deref())
            && before_ref != after_ref
        {
            let range = format!("{before_ref}..{after_ref}");
            commits = self
                .log(path, PULL_LOG_LIMIT, Some(&range), cancel, timeout)
                .await?;
        }

        let mut combined = String::new();
        if !output.stdout.is_empty() {
            combined.push_str(&output.stdout);
        }
        if !output.stderr.is_empty() {
            if !combined.is_empty() && !combined.ends_with('\n') {
                combined.push('\n');
            }
            combined.push_str(&output.stderr);
        }

        Ok(GitPullResult {
            path: path.to_string(),
            before,
            after,
            updated,
            commits,
            output: combined,
        })
    }

    /// `git push`. `force_with_lease` безопаснее обычного `--force`.
    #[allow(clippy::too_many_arguments)]
    pub async fn push(
        &mut self,
        path: &str,
        remote: Option<&str>,
        branch: Option<&str>,
        set_upstream: bool,
        force_with_lease: bool,
        tags: bool,
        cancel: &CancellationToken,
        timeout: Option<Duration>,
    ) -> Result<GitActionResult> {
        validate_path(path)?;
        let mut args = vec!["push".to_string()];
        if set_upstream {
            args.push("-u".to_string());
        }
        if force_with_lease {
            args.push("--force-with-lease".to_string());
        }
        if tags {
            args.push("--tags".to_string());
        }
        if let Some(remote) = remote.filter(|remote| !remote.is_empty()) {
            validate_arg("remote", remote)?;
            args.push(remote.to_string());
        }
        if let Some(branch) = branch.filter(|branch| !branch.is_empty()) {
            validate_arg("branch", branch)?;
            args.push(branch.to_string());
        }
        let command = git_command(path, &args);
        let output = self.run_checked(path, &command, cancel, timeout).await?;
        let status = self.status(path, cancel, timeout).await?;
        Ok(GitActionResult { output, status })
    }

    /// `git clone <url> <path>`.
    #[allow(clippy::too_many_arguments)]
    pub async fn clone(
        &mut self,
        url: &str,
        path: &str,
        branch: Option<&str>,
        depth: Option<u32>,
        recursive: bool,
        cancel: &CancellationToken,
        timeout: Option<Duration>,
    ) -> Result<GitCloneResult> {
        validate_arg("url", url)?;
        validate_path(path)?;
        if depth == Some(0) {
            return Err(SynexError::Git(
                ERR_INVALID,
                "clone depth must be greater than zero".to_string(),
            ));
        }

        let mut command = format!("{GIT_ENV} git clone");
        if let Some(branch) = branch.filter(|branch| !branch.is_empty()) {
            validate_arg("branch", branch)?;
            command.push_str(" --branch ");
            command.push_str(&shell_quote(branch));
        }
        if let Some(depth) = depth {
            command.push_str(" --depth ");
            command.push_str(&depth.to_string());
        }
        if recursive {
            command.push_str(" --recursive");
        }
        command.push(' ');
        command.push_str(&shell_quote(url));
        command.push(' ');
        command.push_str(&quote_path(path));

        let output = self.run_checked(path, &command, cancel, timeout).await?;
        Ok(GitCloneResult {
            url: url.to_string(),
            path: path.to_string(),
            output,
        })
    }

    /// `git init <path>` и состояние нового (или существующего) репозитория.
    pub async fn init(
        &mut self,
        path: &str,
        branch: Option<&str>,
        cancel: &CancellationToken,
        timeout: Option<Duration>,
    ) -> Result<GitActionResult> {
        validate_path(path)?;
        let mut command = format!("{GIT_ENV} git init");
        if let Some(branch) = branch.filter(|branch| !branch.is_empty()) {
            validate_arg("branch", branch)?;
            command.push_str(" --initial-branch=");
            command.push_str(&shell_quote(branch));
        }
        command.push(' ');
        command.push_str(&quote_path(path));

        let output = self.run_checked(path, &command, cancel, timeout).await?;
        let status = self.status(path, cancel, timeout).await?;
        Ok(GitActionResult { output, status })
    }

    /// `git add`: либо `-A`, либо `-u`, либо явные пути.
    pub async fn add(
        &mut self,
        path: &str,
        paths: &[String],
        all: bool,
        update: bool,
        cancel: &CancellationToken,
        timeout: Option<Duration>,
    ) -> Result<GitActionResult> {
        validate_path(path)?;
        let mut args = vec!["add".to_string()];
        if all {
            args.push("-A".to_string());
        } else if update {
            args.push("-u".to_string());
        } else if paths.is_empty() {
            return Err(SynexError::Git(
                ERR_INVALID,
                "git add needs 'paths', 'all' or 'update'".to_string(),
            ));
        }
        if !paths.is_empty() {
            args.push("--".to_string());
            for path in paths {
                validate_arg("path", path)?;
                args.push(path.clone());
            }
        }
        let command = git_command(path, &args);
        let output = self.run_checked(path, &command, cancel, timeout).await?;
        let status = self.status(path, cancel, timeout).await?;
        Ok(GitActionResult { output, status })
    }

    /// `git commit`. Без сообщения разрешён только `--amend` (через `--no-edit`).
    #[allow(clippy::too_many_arguments)]
    pub async fn commit(
        &mut self,
        path: &str,
        message: Option<&str>,
        all: bool,
        amend: bool,
        allow_empty: bool,
        no_verify: bool,
        cancel: &CancellationToken,
        timeout: Option<Duration>,
    ) -> Result<GitActionResult> {
        validate_path(path)?;
        let message = message.map(str::trim).filter(|message| !message.is_empty());
        if message.is_none() && !amend {
            return Err(SynexError::Git(
                ERR_MESSAGE_REQUIRED,
                "commit message is required".to_string(),
            ));
        }

        let mut args = vec!["commit".to_string()];
        if all {
            args.push("-a".to_string());
        }
        if amend {
            args.push("--amend".to_string());
        }
        if allow_empty {
            args.push("--allow-empty".to_string());
        }
        if no_verify {
            args.push("--no-verify".to_string());
        }
        match message {
            Some(message) => {
                args.push("-m".to_string());
                args.push(message.to_string());
            }
            None => args.push("--no-edit".to_string()),
        }

        let command = git_command(path, &args);
        let output = self.run_checked(path, &command, cancel, timeout).await?;
        let status = self.status(path, cancel, timeout).await?;
        Ok(GitActionResult { output, status })
    }

    /// `git checkout [-b] <target> [start_point]`.
    #[allow(clippy::too_many_arguments)]
    pub async fn checkout(
        &mut self,
        path: &str,
        target: &str,
        create: bool,
        start_point: Option<&str>,
        force: bool,
        cancel: &CancellationToken,
        timeout: Option<Duration>,
    ) -> Result<GitActionResult> {
        validate_path(path)?;
        validate_arg("target", target)?;
        let mut args = vec!["checkout".to_string()];
        if create {
            args.push("-b".to_string());
        }
        if force {
            args.push("-f".to_string());
        }
        args.push(target.to_string());
        if create && let Some(start_point) = start_point.filter(|point| !point.is_empty()) {
            validate_arg("start_point", start_point)?;
            args.push(start_point.to_string());
        }
        let command = git_command(path, &args);
        let output = self.run_checked(path, &command, cancel, timeout).await?;
        let status = self.status(path, cancel, timeout).await?;
        Ok(GitActionResult { output, status })
    }

    /// Список локальных веток с признаком текущей и upstream.
    pub async fn branch_list(
        &mut self,
        path: &str,
        cancel: &CancellationToken,
        timeout: Option<Duration>,
    ) -> Result<Vec<GitBranch>> {
        validate_path(path)?;
        let args = vec![
            "branch".to_string(),
            "--format=%(HEAD)\t%(refname:short)\t%(upstream:short)".to_string(),
        ];
        let command = git_command(path, &args);
        let output = self.run_checked(path, &command, cancel, timeout).await?;
        Ok(parse_branches(&output.stdout))
    }

    /// `git branch <name> [start_point]`.
    pub async fn branch_create(
        &mut self,
        path: &str,
        branch: &str,
        start_point: Option<&str>,
        cancel: &CancellationToken,
        timeout: Option<Duration>,
    ) -> Result<GitCommandOutput> {
        validate_path(path)?;
        validate_arg("branch", branch)?;
        let mut args = vec!["branch".to_string(), branch.to_string()];
        if let Some(start_point) = start_point.filter(|point| !point.is_empty()) {
            validate_arg("start_point", start_point)?;
            args.push(start_point.to_string());
        }
        let command = git_command(path, &args);
        self.run_checked(path, &command, cancel, timeout).await
    }

    /// `git branch -d|-D <name>`.
    pub async fn branch_delete(
        &mut self,
        path: &str,
        branch: &str,
        force: bool,
        cancel: &CancellationToken,
        timeout: Option<Duration>,
    ) -> Result<GitActionResult> {
        validate_path(path)?;
        validate_arg("branch", branch)?;
        let args = vec![
            "branch".to_string(),
            if force { "-D" } else { "-d" }.to_string(),
            branch.to_string(),
        ];
        let command = git_command(path, &args);
        let output = self.run_checked(path, &command, cancel, timeout).await?;
        let status = self.status(path, cancel, timeout).await?;
        Ok(GitActionResult { output, status })
    }

    /// `git reset [--hard|--keep] <revision>`.
    pub async fn reset(
        &mut self,
        path: &str,
        revision: Option<&str>,
        hard: bool,
        keep: bool,
        cancel: &CancellationToken,
        timeout: Option<Duration>,
    ) -> Result<GitActionResult> {
        validate_path(path)?;
        let revision = revision
            .filter(|revision| !revision.is_empty())
            .unwrap_or("HEAD");
        validate_arg("revision", revision)?;
        let mut args = vec!["reset".to_string()];
        if hard {
            args.push("--hard".to_string());
        } else if keep {
            args.push("--keep".to_string());
        }
        args.push(revision.to_string());
        let command = git_command(path, &args);
        let output = self.run_checked(path, &command, cancel, timeout).await?;
        let status = self.status(path, cancel, timeout).await?;
        Ok(GitActionResult { output, status })
    }

    /// `git stash list`.
    pub async fn stash_list(
        &mut self,
        path: &str,
        cancel: &CancellationToken,
        timeout: Option<Duration>,
    ) -> Result<Vec<String>> {
        validate_path(path)?;
        let args = vec!["stash".to_string(), "list".to_string()];
        let command = git_command(path, &args);
        let output = self.run_checked(path, &command, cancel, timeout).await?;
        Ok(output
            .stdout
            .lines()
            .filter(|line| !line.is_empty())
            .map(str::to_string)
            .collect())
    }

    /// `git stash push [-u] [-m message]`.
    pub async fn stash_save(
        &mut self,
        path: &str,
        message: Option<&str>,
        include_untracked: bool,
        cancel: &CancellationToken,
        timeout: Option<Duration>,
    ) -> Result<GitActionResult> {
        validate_path(path)?;
        let mut args = vec!["stash".to_string(), "push".to_string()];
        if include_untracked {
            args.push("-u".to_string());
        }
        if let Some(message) = message.map(str::trim).filter(|message| !message.is_empty()) {
            args.push("-m".to_string());
            args.push(message.to_string());
        }
        let command = git_command(path, &args);
        let output = self.run_checked(path, &command, cancel, timeout).await?;
        let status = self.status(path, cancel, timeout).await?;
        Ok(GitActionResult { output, status })
    }

    /// `git stash pop [stash@{N}]`.
    pub async fn stash_pop(
        &mut self,
        path: &str,
        index: Option<u32>,
        cancel: &CancellationToken,
        timeout: Option<Duration>,
    ) -> Result<GitActionResult> {
        self.stash_change(path, "pop", index, cancel, timeout).await
    }

    /// `git stash apply [stash@{N}]`.
    pub async fn stash_apply(
        &mut self,
        path: &str,
        index: Option<u32>,
        cancel: &CancellationToken,
        timeout: Option<Duration>,
    ) -> Result<GitActionResult> {
        self.stash_change(path, "apply", index, cancel, timeout)
            .await
    }

    /// `git stash drop [stash@{N}]`.
    pub async fn stash_drop(
        &mut self,
        path: &str,
        index: Option<u32>,
        cancel: &CancellationToken,
        timeout: Option<Duration>,
    ) -> Result<GitActionResult> {
        self.stash_change(path, "drop", index, cancel, timeout)
            .await
    }

    async fn stash_change(
        &mut self,
        path: &str,
        action: &str,
        index: Option<u32>,
        cancel: &CancellationToken,
        timeout: Option<Duration>,
    ) -> Result<GitActionResult> {
        validate_path(path)?;
        let mut args = vec!["stash".to_string(), action.to_string()];
        if let Some(index) = index {
            args.push(format!("stash@{{{index}}}"));
        }
        let command = git_command(path, &args);
        let output = self.run_checked(path, &command, cancel, timeout).await?;
        let status = self.status(path, cancel, timeout).await?;
        Ok(GitActionResult { output, status })
    }

    /// `git tag --list`.
    pub async fn tag_list(
        &mut self,
        path: &str,
        cancel: &CancellationToken,
        timeout: Option<Duration>,
    ) -> Result<Vec<String>> {
        validate_path(path)?;
        let args = vec!["tag".to_string(), "--list".to_string()];
        let command = git_command(path, &args);
        let output = self.run_checked(path, &command, cancel, timeout).await?;
        Ok(output
            .stdout
            .lines()
            .filter(|line| !line.is_empty())
            .map(str::to_string)
            .collect())
    }

    /// `git tag [-f] [-a -m message] <tag>`.
    pub async fn tag_create(
        &mut self,
        path: &str,
        tag: &str,
        message: Option<&str>,
        force: bool,
        cancel: &CancellationToken,
        timeout: Option<Duration>,
    ) -> Result<GitCommandOutput> {
        validate_path(path)?;
        validate_arg("tag", tag)?;
        let mut args = vec!["tag".to_string()];
        if force {
            args.push("-f".to_string());
        }
        if let Some(message) = message.map(str::trim).filter(|message| !message.is_empty()) {
            args.push("-a".to_string());
            args.push("-m".to_string());
            args.push(message.to_string());
        }
        args.push(tag.to_string());
        let command = git_command(path, &args);
        self.run_checked(path, &command, cancel, timeout).await
    }

    /// `git tag -d <tag>`.
    pub async fn tag_delete(
        &mut self,
        path: &str,
        tag: &str,
        cancel: &CancellationToken,
        timeout: Option<Duration>,
    ) -> Result<GitCommandOutput> {
        validate_path(path)?;
        validate_arg("tag", tag)?;
        let args = vec!["tag".to_string(), "-d".to_string(), tag.to_string()];
        let command = git_command(path, &args);
        self.run_checked(path, &command, cancel, timeout).await
    }

    /// `git remote -v`.
    pub async fn remote_list(
        &mut self,
        path: &str,
        cancel: &CancellationToken,
        timeout: Option<Duration>,
    ) -> Result<Vec<GitRemote>> {
        validate_path(path)?;
        let args = vec!["remote".to_string(), "-v".to_string()];
        let command = git_command(path, &args);
        let output = self.run_checked(path, &command, cancel, timeout).await?;
        Ok(parse_remotes(&output.stdout))
    }

    /// `git pull --ff-only`, затем команда в папке репозитория.
    ///
    /// Команда намеренно передаётся в shell как есть: это сценарий деплоя
    /// (`docker compose up -d --build`, перезапуск сервиса и т. п.).
    pub async fn deploy(
        &mut self,
        path: &str,
        command: Option<&str>,
        only_if_updated: bool,
        command_timeout: Duration,
        cancel: &CancellationToken,
    ) -> Result<GitDeployResult> {
        validate_path(path)?;
        let pull = self.pull(path, cancel, Some(DEFAULT_TIMEOUT)).await?;
        let mut command_result = None;

        if let Some(command) = command.filter(|command| !command.trim().is_empty())
            && (pull.updated || !only_if_updated)
        {
            let script = format!("cd -- {} && {}", quote_path(path), command);
            let started = Instant::now();
            let result = self.run(&script, cancel, Some(command_timeout)).await;
            let duration_ms = started.elapsed().as_millis() as u64;
            let output = match result {
                Ok(output) => GitDeployCommand {
                    command: command.to_string(),
                    exit_code: output.exit_code,
                    stdout: output.stdout,
                    stderr: output.stderr,
                    timed_out: false,
                    duration_ms,
                },
                Err(SynexError::Git(code, _)) if code == ERR_TIMEOUT => GitDeployCommand {
                    command: command.to_string(),
                    exit_code: 124,
                    stdout: String::new(),
                    stderr: String::new(),
                    timed_out: true,
                    duration_ms,
                },
                Err(err) => return Err(err),
            };
            command_result = Some(output);
        }

        let ok = command_result
            .as_ref()
            .is_none_or(|command| command.exit_code == 0 && !command.timed_out);
        Ok(GitDeployResult {
            path: path.to_string(),
            ok,
            pull,
            command: command_result,
        })
    }

    async fn status_raw(
        &mut self,
        path: &str,
        cancel: &CancellationToken,
        timeout: Option<Duration>,
    ) -> Result<GitStatus> {
        let args = vec![
            "-c".to_string(),
            "core.quotePath=false".to_string(),
            "status".to_string(),
            "--porcelain=v2".to_string(),
            "--branch".to_string(),
        ];
        let command = git_command(path, &args);
        let output = self.run_checked(path, &command, cancel, timeout).await?;
        let mut status = parse_status(&output.stdout);
        status.path = path.to_string();
        Ok(status)
    }

    async fn run_checked(
        &mut self,
        path: &str,
        command: &str,
        cancel: &CancellationToken,
        timeout: Option<Duration>,
    ) -> Result<GitCommandOutput> {
        let output = self.run(command, cancel, timeout).await?;
        classify(path, &output)?;
        Ok(output)
    }

    /// Запуск команды с отменой и необязательным таймаутом.
    ///
    /// Таймаут отменяет внутренний токен: `execute_command_cancellable` шлёт
    /// удалённому процессу TERM, затем KILL. Снаружи это отличается от
    /// пользовательской отмены кодом `git_timeout`.
    async fn run(
        &mut self,
        command: &str,
        cancel: &CancellationToken,
        timeout: Option<Duration>,
    ) -> Result<GitCommandOutput> {
        if cancel.is_cancelled() {
            return Err(SynexError::Cancelled);
        }

        let inner = cancel.child_token();
        let timed_out = Arc::new(AtomicBool::new(false));
        let timer = timeout.map(|duration| {
            let inner = inner.clone();
            let timed_out = Arc::clone(&timed_out);
            tokio::spawn(async move {
                tokio::time::sleep(duration).await;
                timed_out.store(true, Ordering::SeqCst);
                inner.cancel();
            })
        });

        let result = self
            .session
            .execute_command_cancellable(command, &inner)
            .await;
        if let Some(timer) = timer {
            timer.abort();
        }

        match result {
            Ok(output) => Ok(GitCommandOutput {
                exit_code: output.exit_code,
                stdout: output.stdout,
                stderr: output.stderr,
            }),
            Err(SynexError::Cancelled) if timed_out.load(Ordering::SeqCst) => {
                let seconds = timeout.map(|duration| duration.as_secs()).unwrap_or(0);
                Err(SynexError::Git(
                    ERR_TIMEOUT,
                    format!("git did not finish within {seconds} s"),
                ))
            }
            Err(err) => Err(err),
        }
    }
}

fn validate_path(path: &str) -> Result<()> {
    validate_arg("repository path", path)
}

fn validate_arg(name: &str, value: &str) -> Result<()> {
    if value.trim().is_empty() {
        return Err(SynexError::Git(ERR_INVALID, format!("{name} is empty")));
    }
    if value.chars().any(char::is_control) {
        return Err(SynexError::Git(
            ERR_INVALID,
            format!("{name} contains control characters"),
        ));
    }
    Ok(())
}

fn shell_quote(value: &str) -> String {
    format!("'{}'", value.replace('\'', "'\"'\"'"))
}

/// Путь для shell сервера. `~` и `~/...` раскрываются в домашнюю папку,
/// остальное уходит в кавычках. Относительный путь считается от домашней папки,
/// как и у служебных команд backend.
fn quote_path(path: &str) -> String {
    if path == "~" {
        return "\"$HOME\"".to_string();
    }
    if let Some(rest) = path.strip_prefix("~/") {
        let rest = normalize_posix(rest);
        return if rest.is_empty() {
            "\"$HOME\"".to_string()
        } else {
            format!("\"$HOME\"/{}", shell_quote(&rest))
        };
    }
    shell_quote(path)
}

fn normalize_posix(path: &str) -> String {
    let mut parts: Vec<&str> = Vec::new();
    for part in path.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            other => parts.push(other),
        }
    }
    parts.join("/")
}

fn git_command(path: &str, args: &[String]) -> String {
    let quoted = args
        .iter()
        .map(|arg| shell_quote(arg))
        .collect::<Vec<_>>()
        .join(" ");
    format!("{GIT_ENV} git -C {} {}", quote_path(path), quoted)
}

fn classify(path: &str, output: &GitCommandOutput) -> Result<()> {
    if output.exit_code == 0 {
        return Ok(());
    }

    let message = if !output.stderr.trim().is_empty() {
        output.stderr.trim()
    } else {
        output.stdout.trim()
    };
    let message = if message.is_empty() {
        format!("git exited with {}", output.exit_code)
    } else {
        message.to_string()
    };
    let lower = message.to_lowercase();

    if output.exit_code == 127
        || lower.contains("git: not found")
        || lower.contains("git: command not found")
    {
        return Err(SynexError::Git(
            ERR_NOT_INSTALLED,
            format!("git is not installed on the server: {message}"),
        ));
    }
    if lower.contains("cannot change to") {
        return Err(SynexError::Git(
            ERR_PATH_NOT_FOUND,
            format!("directory {path} not found on the server: {message}"),
        ));
    }
    if lower.contains("not a git repository") {
        return Err(SynexError::Git(
            ERR_NOT_A_REPOSITORY,
            format!("{path} is not a git repository: {message}"),
        ));
    }
    if lower.contains("does not have any commits yet") {
        return Err(SynexError::Git(ERR_NO_COMMITS, message));
    }
    if lower.contains("nothing to commit") || lower.contains("no changes added to commit") {
        return Err(SynexError::Git(ERR_NOTHING_TO_COMMIT, message));
    }
    if lower.contains("author identity unknown") || lower.contains("please tell me who you are") {
        return Err(SynexError::Git(ERR_IDENTITY_UNKNOWN, message));
    }
    if lower.contains("branch named") && lower.contains("already exists") {
        return Err(SynexError::Git(ERR_BRANCH_EXISTS, message));
    }
    if lower.contains("not fully merged") {
        return Err(SynexError::Git(ERR_BRANCH_NOT_MERGED, message));
    }
    if lower.contains("tag") && lower.contains("already exists") {
        return Err(SynexError::Git(ERR_TAG_EXISTS, message));
    }
    if lower.contains("no stash entries found") {
        return Err(SynexError::Git(ERR_STASH_EMPTY, message));
    }
    if lower.contains("already exists and is not an empty directory")
        || lower.contains("destination path") && lower.contains("already exists")
    {
        return Err(SynexError::Git(ERR_PATH_EXISTS, message));
    }
    if lower.contains("unknown revision")
        || lower.contains("bad revision")
        || lower.contains("invalid reference")
        || lower.contains("did not match any")
        || (lower.contains("remote branch") && lower.contains("not found"))
    {
        return Err(SynexError::Git(ERR_REF_NOT_FOUND, message));
    }

    for (marker, code, hint) in CONFLICTS {
        if lower.contains(marker) {
            return Err(SynexError::Git(code, format!("{hint}: {message}")));
        }
    }
    if lower.contains("automatic merge failed")
        || lower.contains("fix conflicts")
        || lower.contains("conflict (")
    {
        return Err(SynexError::Git(ERR_CONFLICT, message));
    }
    if lower.contains("failed to push some refs")
        || lower.contains("non-fast-forward")
        || lower.contains("fetch first")
        || lower.contains("protected branch")
        || lower.contains("pre-receive hook declined")
    {
        return Err(SynexError::Git(ERR_PUSH_REJECTED, message));
    }
    if REMOTE_ERRORS.iter().any(|marker| lower.contains(marker)) {
        return Err(SynexError::Git(
            ERR_REMOTE_UNAVAILABLE,
            format!(
                "the remote is not available from the server: {message}. A private repository \
                 must be reachable with the server's SSH key or saved credentials"
            ),
        ));
    }

    Err(SynexError::Git(ERR_COMMAND_FAILED, message))
}

const CONFLICTS: [(&str, &str, &str); 4] = [
    (
        "would be overwritten by",
        ERR_LOCAL_CHANGES,
        "local changes on the server would be overwritten: commit or stash them first",
    ),
    (
        "not possible to fast-forward",
        ERR_NOT_FAST_FORWARD,
        "the server branch has its own commits: it cannot be fast-forwarded to the remote",
    ),
    (
        "no tracking information",
        ERR_NO_UPSTREAM,
        "the current branch has no upstream branch to pull from",
    ),
    (
        "not currently on a branch",
        ERR_DETACHED_HEAD,
        "the repository is in detached HEAD state: check out a branch first",
    ),
];

const REMOTE_ERRORS: [&str; 12] = [
    "could not read from remote repository",
    "unable to access",
    "authentication failed",
    "could not read username",
    "permission denied (publickey",
    "host key verification failed",
    "repository not found",
    "could not resolve host",
    "connection timed out",
    "terminal prompts disabled",
    "has no upstream branch",
    "permission to",
];

fn parse_status(stdout: &str) -> GitStatus {
    let mut status = GitStatus::default();

    for line in stdout.lines() {
        if let Some(rest) = line.strip_prefix("# ") {
            let (key, value) = rest.split_once(' ').unwrap_or((rest, ""));
            match key {
                "branch.oid" => {
                    status.head = if value == "(initial)" {
                        None
                    } else {
                        Some(value.to_string())
                    };
                }
                "branch.head" => {
                    status.branch = if value == "(detached)" {
                        None
                    } else {
                        Some(value.to_string())
                    };
                }
                "branch.upstream" => {
                    status.upstream = if value.is_empty() {
                        None
                    } else {
                        Some(value.to_string())
                    };
                }
                "branch.ab" => {
                    let mut parts = value.split_whitespace();
                    status.ahead = parts
                        .next()
                        .and_then(|value| value.strip_prefix('+'))
                        .and_then(|value| value.parse().ok());
                    status.behind = parts
                        .next()
                        .and_then(|value| value.strip_prefix('-'))
                        .and_then(|value| value.parse().ok());
                }
                _ => {}
            }
        } else if let Some(rest) = line.strip_prefix("1 ") {
            // 1 <XY> <sub> <mH> <mI> <mW> <hH> <hI> <path>
            let parts: Vec<&str> = rest.splitn(8, ' ').collect();
            if parts.len() == 8 {
                status
                    .changes
                    .push(change("changed", parts[0], parts[7], None));
            }
        } else if let Some(rest) = line.strip_prefix("2 ") {
            // 2 <XY> <sub> <mH> <mI> <mW> <hH> <hI> <X><score> <path><tab><orig>
            let parts: Vec<&str> = rest.splitn(9, ' ').collect();
            if parts.len() == 9 {
                let (target, source) = parts[8].split_once('\t').unwrap_or((parts[8], ""));
                let orig_path = if source.is_empty() {
                    None
                } else {
                    Some(unquote_path(source))
                };
                status
                    .changes
                    .push(change("renamed", parts[0], target, orig_path));
            }
        } else if let Some(rest) = line.strip_prefix("u ") {
            // u <XY> <sub> <m1> <m2> <m3> <mW> <h1> <h2> <h3> <path>
            let parts: Vec<&str> = rest.splitn(10, ' ').collect();
            if parts.len() == 10 {
                status
                    .changes
                    .push(change("conflict", parts[0], parts[9], None));
            }
        } else if let Some(path) = line.strip_prefix("? ") {
            status.changes.push(GitChange {
                path: unquote_path(path),
                kind: "untracked".to_string(),
                index: "?".to_string(),
                worktree: "?".to_string(),
                orig_path: None,
            });
        }
    }

    status.clean = status.changes.is_empty();
    status.detached = status.head.is_some() && status.branch.is_none();
    status
}

fn change(kind: &str, xy: &str, path: &str, orig_path: Option<String>) -> GitChange {
    let mut chars = xy.chars();
    GitChange {
        path: unquote_path(path),
        kind: kind.to_string(),
        index: chars.next().unwrap_or('.').to_string(),
        worktree: chars.next().unwrap_or('.').to_string(),
        orig_path,
    }
}

fn parse_log(stdout: &str) -> Vec<GitCommit> {
    stdout
        .lines()
        .filter_map(|line| {
            let mut parts = line.splitn(6, FIELD_SEPARATOR);
            let hash = parts.next()?;
            let short_hash = parts.next()?;
            let author_name = parts.next()?;
            let author_email = parts.next()?;
            let date = parts.next()?;
            let subject = parts.next()?;
            if hash.is_empty() {
                return None;
            }
            Some(GitCommit {
                hash: hash.to_string(),
                short_hash: short_hash.to_string(),
                author_name: author_name.to_string(),
                author_email: author_email.to_string(),
                date: if date.is_empty() {
                    None
                } else {
                    Some(date.to_string())
                },
                subject: subject.to_string(),
            })
        })
        .collect()
}

fn parse_branches(stdout: &str) -> Vec<GitBranch> {
    stdout
        .lines()
        .filter_map(|line| {
            let mut parts = line.splitn(3, '\t');
            let head = parts.next()?;
            let name = parts.next()?;
            let upstream = parts.next().unwrap_or("");
            if name.is_empty() {
                return None;
            }
            Some(GitBranch {
                name: name.to_string(),
                current: head.trim() == "*",
                upstream: if upstream.is_empty() {
                    None
                } else {
                    Some(upstream.to_string())
                },
            })
        })
        .collect()
}

fn parse_remotes(stdout: &str) -> Vec<GitRemote> {
    stdout
        .lines()
        .filter_map(|line| {
            let (name, rest) = line.split_once('\t')?;
            let (url, kind) = rest.rsplit_once(' ')?;
            let kind = kind.trim_start_matches('(').trim_end_matches(')');
            if name.is_empty() || url.is_empty() {
                return None;
            }
            Some(GitRemote {
                name: name.to_string(),
                url: url.to_string(),
                kind: kind.to_string(),
            })
        })
        .collect()
}

/// Путь из вывода git в кавычках C-стиля: `"a\\"b"` → `a"b`,
/// `"\\303\\274"` → `ü`.
fn unquote_path(path: &str) -> String {
    if path.len() < 2 || !path.starts_with('"') || !path.ends_with('"') {
        return path.to_string();
    }

    let bytes = path.as_bytes();
    let mut raw = Vec::with_capacity(bytes.len());
    let mut index = 1;
    let end = bytes.len() - 1;
    while index < end {
        if bytes[index] == b'\\' && index + 1 < end {
            if index + 3 < end
                && bytes[index + 1..index + 4]
                    .iter()
                    .all(|byte| (b'0'..=b'7').contains(byte))
            {
                let octal = std::str::from_utf8(&bytes[index + 1..index + 4]).unwrap();
                if let Ok(value) = u8::from_str_radix(octal, 8) {
                    raw.push(value);
                    index += 4;
                    continue;
                }
            }
            raw.push(match bytes[index + 1] {
                b'n' => b'\n',
                b't' => b'\t',
                b'r' => b'\r',
                b'a' => 7,
                b'b' => 8,
                b'"' => b'"',
                b'\\' => b'\\',
                other => other,
            });
            index += 2;
        } else {
            raw.push(bytes[index]);
            index += 1;
        }
    }
    String::from_utf8_lossy(&raw).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn output(exit_code: i32, stderr: &str) -> GitCommandOutput {
        GitCommandOutput {
            exit_code,
            stdout: String::new(),
            stderr: stderr.to_string(),
        }
    }

    #[test]
    fn shell_quote_escapes_single_quotes() {
        assert_eq!(shell_quote("it's fine"), "'it'\"'\"'s fine'");
    }

    #[test]
    fn quote_path_expands_home() {
        assert_eq!(quote_path("~"), "\"$HOME\"");
        assert_eq!(quote_path("~/apps/api"), "\"$HOME\"/'apps/api'");
        assert_eq!(quote_path("~/apps/../api"), "\"$HOME\"/'api'");
        assert_eq!(quote_path("~/"), "\"$HOME\"");
    }

    #[test]
    fn normalize_posix_removes_dot_segments() {
        assert_eq!(normalize_posix("a/./b/../c"), "a/c");
        assert_eq!(normalize_posix("../a"), "a");
    }

    #[test]
    fn parse_status_reads_branch_and_changes() {
        let stdout = "# branch.oid 0123456789abcdef\n\
                      # branch.head main\n\
                      # branch.upstream origin/main\n\
                      # branch.ab +2 -1\n\
                      1 .M N... 100644 100644 100644 abcdef abcdef src/main.rs\n\
                      ? notes.txt\n";
        let status = parse_status(stdout);
        assert_eq!(status.head.as_deref(), Some("0123456789abcdef"));
        assert_eq!(status.branch.as_deref(), Some("main"));
        assert_eq!(status.upstream.as_deref(), Some("origin/main"));
        assert_eq!(status.ahead, Some(2));
        assert_eq!(status.behind, Some(1));
        assert!(!status.detached);
        assert!(!status.clean);
        assert_eq!(status.changes.len(), 2);
        assert_eq!(status.changes[0].kind, "changed");
        assert_eq!(status.changes[0].path, "src/main.rs");
        assert_eq!(status.changes[0].index, ".");
        assert_eq!(status.changes[0].worktree, "M");
        assert_eq!(status.changes[1].kind, "untracked");
        assert_eq!(status.changes[1].path, "notes.txt");
    }

    #[test]
    fn parse_status_reads_renamed_and_detached() {
        let stdout = "# branch.oid abc\n\
                      # branch.head (detached)\n\
                      2 R. N... 100644 100644 100644 aaaa bbbb R100 new name.txt\told name.txt\n";
        let status = parse_status(stdout);
        assert!(status.detached);
        assert_eq!(status.branch, None);
        assert_eq!(status.changes[0].kind, "renamed");
        assert_eq!(status.changes[0].path, "new name.txt");
        assert_eq!(status.changes[0].orig_path.as_deref(), Some("old name.txt"));
    }

    #[test]
    fn parse_status_initial_repository_is_clean() {
        let status = parse_status("# branch.oid (initial)\n# branch.head main\n");
        assert_eq!(status.head, None);
        assert_eq!(status.branch.as_deref(), Some("main"));
        assert!(!status.detached);
        assert!(status.clean);
    }

    #[test]
    fn parse_log_keeps_separator_inside_subject() {
        let stdout = "abc\u{1f}abc\u{1f}Ann\u{1f}ann@example.com\u{1f}2026-01-01T00:00:00+00:00\u{1f}subject\u{1f}tail\n";
        let commits = parse_log(stdout);
        assert_eq!(commits.len(), 1);
        assert_eq!(commits[0].subject, "subject\u{1f}tail");
    }

    #[test]
    fn parse_branches_marks_current_and_upstream() {
        let stdout = "*\tmain\torigin/main\n \tdev\t\n";
        let branches = parse_branches(stdout);
        assert_eq!(branches.len(), 2);
        assert!(branches[0].current);
        assert_eq!(branches[0].name, "main");
        assert_eq!(branches[0].upstream.as_deref(), Some("origin/main"));
        assert!(!branches[1].current);
        assert_eq!(branches[1].upstream, None);
    }

    #[test]
    fn parse_remotes_reads_fetch_and_push() {
        let stdout =
            "origin\tgit@example.com:app.git (fetch)\norigin\tgit@example.com:app.git (push)\n";
        let remotes = parse_remotes(stdout);
        assert_eq!(remotes.len(), 2);
        assert_eq!(remotes[0].name, "origin");
        assert_eq!(remotes[0].url, "git@example.com:app.git");
        assert_eq!(remotes[0].kind, "fetch");
        assert_eq!(remotes[1].kind, "push");
    }

    #[test]
    fn classify_maps_known_errors() {
        let error = classify("~/app", &output(1, "fatal: not a git repository")).unwrap_err();
        assert!(matches!(error, SynexError::Git(ERR_NOT_A_REPOSITORY, _)));

        let error =
            classify("~/app", &output(1, "fatal: Not possible to fast-forward")).unwrap_err();
        assert!(matches!(error, SynexError::Git(ERR_NOT_FAST_FORWARD, _)));

        let error = classify("~/app", &output(1, "fatal: could not read Username")).unwrap_err();
        assert!(matches!(error, SynexError::Git(ERR_REMOTE_UNAVAILABLE, _)));

        let error = classify("~/app", &output(1, "error: failed to push some refs")).unwrap_err();
        assert!(matches!(error, SynexError::Git(ERR_PUSH_REJECTED, _)));
    }

    #[test]
    fn classify_keeps_success_untouched() {
        assert!(classify("~/app", &output(0, "")).is_ok());
    }

    #[test]
    fn status_serializes_in_backend_shape() {
        let status = GitStatus {
            path: "~/app".to_string(),
            branch: Some("main".to_string()),
            clean: true,
            ..GitStatus::default()
        };
        let json = serde_json::to_value(&status).unwrap();
        assert_eq!(json["path"], "~/app");
        assert_eq!(json["head"], serde_json::Value::Null);
        assert_eq!(json["branch"], "main");
        assert_eq!(json["detached"], false);
        assert_eq!(json["upstream"], serde_json::Value::Null);
        assert_eq!(json["ahead"], serde_json::Value::Null);
        assert_eq!(json["behind"], serde_json::Value::Null);
        assert_eq!(json["last_commit"], serde_json::Value::Null);
    }

    #[test]
    fn validate_arg_rejects_empty_and_control_characters() {
        assert!(validate_arg("path", " ").is_err());
        assert!(validate_arg("path", "a\nb").is_err());
        assert!(validate_arg("path", "~/app").is_ok());
    }

    #[test]
    fn unquote_path_handles_c_escapes_and_utf8_bytes() {
        assert_eq!(unquote_path("\"a\\\\b\""), "a\\b");
        assert_eq!(unquote_path("\"\\303\\274\""), "ü");
        assert_eq!(unquote_path("plain"), "plain");
    }
}
