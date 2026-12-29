#!/bin/sh
set -eu

root=$1
package=$2
pid=$3
stage=${0%/*}
case "$stage" in
    "${root%/*}"/.animethemes-update-*) ;;
    *) echo 'Invalid update staging directory.' >&2; exit 1 ;;
esac
test "${package%/*}" = "$stage/unpacked"

while kill -0 "$pid" 2>/dev/null; do sleep 1; done

trap 'rm -rf -- "$stage"' EXIT
backup="$stage/backup"
files="animethemes-encoder README.md LICENSE"

install_update() {
    mkdir "$backup" || return 1
    for file in $files; do
        test -f "$package/$file" || return 1
        if test -f "$root/$file"; then
            cp -p "$root/$file" "$backup/$file" || return 1
        fi
    done

    modified=""
    for file in $files; do
        if ! mv -f "$package/$file" "$root/$file"; then
            if ! restore_update; then
                trap - EXIT
                echo "Could not restore the previous application. Backup: $backup" >&2
                exit 1
            fi
            return 1
        fi
        modified="$modified $file"
    done
}

restore_update() {
    for file in $modified; do
        if test -f "$backup/$file"; then
            mv -f "$backup/$file" "$root/$file" || return 1
        else
            rm -f -- "$root/$file" || return 1
        fi
    done
}

if ! install_update; then
    echo 'Could not install the update. Restarting the current application.' >&2
fi
(cd "$root" && exec ./animethemes-encoder) &
