#!/usr/bin/env bash
set -euo pipefail

destination=${1:-https://oauth2@codelab.tpu.ru/zeroddp/synex.git}
if [[ $# -eq 0 && -z ${GITLAB_SYNEX:-} ]]; then
    echo "::error::Set the GitHub Actions secret GITLAB_SYNEX to a CodeLab token with write_repository."
    exit 1
fi

if [[ $# -eq 0 ]]; then
    askpass=$(mktemp)
    trap 'rm -f -- "$askpass"' EXIT
    cat >"$askpass" <<'ASKPASS'
#!/usr/bin/env sh
printf '%s\n' "$GITLAB_SYNEX"
ASKPASS
    chmod 700 "$askpass"
    export GIT_ASKPASS="$askpass"
fi
export GIT_TERMINAL_PROMPT=0

# Push main first so a new project initializes with the intended default branch.
git -c credential.helper= push "$destination" refs/remotes/origin/main:refs/heads/main

refs=()
while IFS=' ' read -r ref symbolic; do
    [[ -z "$symbolic" && "$ref" != refs/remotes/origin/main ]] || continue
    if [[ "$ref" == refs/remotes/origin/* ]]; then
        refs+=("$ref:refs/heads/${ref#refs/remotes/origin/}")
    else
        refs+=("$ref:$ref")
    fi
done < <(git for-each-ref --format='%(refname) %(symref)' refs/remotes/origin/ refs/tags/)

if (( ${#refs[@]} )); then
    git -c credential.helper= push --atomic "$destination" "${refs[@]}"
fi
