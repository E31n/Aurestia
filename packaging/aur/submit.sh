#!/usr/bin/env bash
# Run from the repository root, after makepkg has validated the generated recipe.
set -euo pipefail
: "${AUR_SSH_PRIVATE_KEY:?Set the AUR_SSH_PRIVATE_KEY secret}"
: "${AUR_GIT_NAME:?Set AUR_GIT_NAME}" "${AUR_GIT_EMAIL:?Set AUR_GIT_EMAIL}" "${AUR_KNOWN_HOSTS:?Set AUR_KNOWN_HOSTS}"
recipe="$PWD/distribution/aurestia-bin"
work=$(mktemp -d)
trap 'rm -f -- "$work/key" "$work/known_hosts"' EXIT
umask 077
printf '%s\n' "$AUR_SSH_PRIVATE_KEY" | tr -d '\r' > "$work/key"
unset AUR_SSH_PRIVATE_KEY
printf '%s\n' "$AUR_KNOWN_HOSTS" > "$work/known_hosts"
export GIT_SSH_COMMAND="ssh -i $work/key -o IdentitiesOnly=yes -o BatchMode=yes -o StrictHostKeyChecking=yes -o UserKnownHostsFile=$work/known_hosts"
# Never execute a recipe from the remote checkout or follow file links from it.
git -c init.defaultBranch=master clone --no-checkout ssh://aur@aur.archlinux.org/aurestia-bin.git "$work/aur"
cd "$work/aur"
git config user.name "$AUR_GIT_NAME"
git config user.email "$AUR_GIT_EMAIL"
if git rev-parse --verify -q HEAD >/dev/null; then
    git read-tree HEAD
    git show HEAD:.SRCINFO > "$work/previous"
    old=$(awk '$1 == "pkgver" {print $3; exit}' "$work/previous")
    [[ "$old" =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]] || { echo "Unknown AUR version. Review manually."; exit 1; }
    if [[ $(awk '$1 == "epoch" {print $3}' "$work/previous") ]]; then
        echo "Review the current AUR epoch before publishing."
        exit 1
    fi
    new=$(awk '$1 == "pkgver" {print $3; exit}' "$recipe/.SRCINFO")
    if [[ "$old" == "$new" ]]; then
        echo "aurestia-bin $new already exists. No update needed."
        exit 0
    fi
    if [[ $(printf '%s\n' "$old" "$new" | sort -V | head -n1) != "$old" ]]; then
        echo "Refusing to downgrade aurestia-bin from $old to $new."
        exit 1
    fi
fi
cp "$recipe"/{PKGBUILD,.SRCINFO,aurestia.desktop} .
git add -- PKGBUILD .SRCINFO aurestia.desktop
git commit -m "Update aurestia-bin to $RELEASE_TAG"
git push origin HEAD:master
