//! Общие помощники для безопасной сборки shell-команд на удалённом сервере.

/// Заключает значение в одинарные кавычки для POSIX shell.
pub(crate) fn shell_quote(value: &str) -> String {
    format!("'{}'", value.replace('\'', "'\"'\"'"))
}

/// Путь для shell сервера. `~` и `~/...` раскрываются в домашнюю папку,
/// остальное уходит в кавычках. Относительный путь считается от домашней папки,
/// как и у служебных команд backend.
pub(crate) fn quote_path(path: &str) -> String {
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

pub(crate) fn normalize_posix(path: &str) -> String {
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
