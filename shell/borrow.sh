# Runs the line saved by Ricochet, then records the folder and any changed
# variables. Writes state.cmd for CMD and state.txt for PowerShell.
__r_dir=$(cygpath -u "$RICOCHET_SESSION")
declare -A __r_old
while IFS='=' read -r -d '' __r_k __r_v; do __r_old[$__r_k]=$__r_v; done < <(env -0)

__r_save() {
    local code=$? k v cwd
    trap - EXIT
    cwd=$(pwd -W)
    cwd=${cwd//\//\\}
    printf '%s\0' "$cwd" > "$__r_dir/state.txt"
    printf '@echo off\r\ncd /d "%s"\r\n' "${cwd//%/%%}" > "$__r_dir/state.cmd"
    while IFS='=' read -r -d '' k v; do
        case $k in
            # Bash rewrites these for itself.
            PATH|PWD|OLDPWD|SHLVL|_|RICOCHET_*|*[!A-Za-z0-9_]*) continue ;;
        esac
        [ "${__r_old[$k]+x}${__r_old[$k]}" = "x$v" ] && continue
        case $v in *\"*|*$'\n'*|*$'\r'*) continue ;; esac
        printf '%s=%s\0' "$k" "$v" >> "$__r_dir/state.txt"
        printf 'set "%s=%s"\r\n' "$k" "${v//%/%%}" >> "$__r_dir/state.cmd"
    done < <(env -0)
    exit $code
}
trap __r_save EXIT
eval "$(cat "$__r_dir/line.txt")"
