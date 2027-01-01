#!/bin/sh
# Tests package-name.sh in throwaway repositories, one check for each rule in
# the Verification section of .rules/claude/packaging.md and for each field.
#
# Requirements: None
# Plans: 33@plans/20270101_014653_deb-and-windows-packages.md
set -eu

name=$(cd "$(dirname "$0")" && pwd)/package-name.sh
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

# Keep the caller's Git settings and repository out of the tests.
unset GIT_DIR GIT_WORK_TREE GIT_INDEX_FILE PACKAGE_TAG
export HOME="$work" GIT_CONFIG_GLOBAL=/dev/null GIT_CONFIG_NOSYSTEM=1
export GIT_CEILING_DIRECTORIES="$work"
export GIT_AUTHOR_NAME=t GIT_AUTHOR_EMAIL=t@example.com
export GIT_COMMITTER_NAME=t GIT_COMMITTER_EMAIL=t@example.com
# The author date differs, and the committer date is already the 9th in UTC.
export GIT_AUTHOR_DATE='2026-11-01T12:00:00+0000'
export GIT_COMMITTER_DATE='2026-12-08T22:00:00-0500'

count=0
failed=0

# check DESCRIPTION EXPECTED: runs the script, EXPECTED is its output, or
# "fail: TEXT" when it must fail with TEXT in the message.
check() {
    count=$((count + 1))
    if out=$(sh "$name" file pkg deb 2>&1); then :; else out="fail: $out"; fi
    case "$2" in
        fail:*) case "$out" in fail:*"${2#fail: }"*) return ;; esac ;;
        *) [ "$out" != "$2" ] || return 0 ;;
    esac
    failed=$((failed + 1))
    printf 'FAILED %s\n  expected %s\n  got      %s\n' "$1" "$2" "$out"
}

# repo NAME [INIT OPTION]: makes a repository with one commit and enters it.
repo() {
    git init -q ${2-} "$work/$1"
    cd "$work/$1"
    echo one >file
    git add file
    git commit -q -m one
    id=$(git rev-parse HEAD | cut -c1-12)
}

repo basic
check 'untagged, clean' "pkg~git20261209.$id.deb"
echo two >file
check 'unstaged change' "pkg~git20261209.$id.dirty.deb"
git add file
check 'staged change' "pkg~git20261209.$id.dirty.deb"
git reset -q --hard
echo new >untracked
git config status.showUntrackedFiles no
check 'untracked file' "pkg~git20261209.$id.dirty.deb"
git tag v1.0.0
check 'tagged, dirty' "pkg-v1.0.0~git20261209.$id.dirty.deb"
rm untracked
check 'tagged, clean' "pkg-v1.0.0~git20261209.$id.deb"

git tag -a -m annotated v1.0.1
check 'several tags' 'fail: several tags'
export PACKAGE_TAG=v1.0.1
check 'several tags, one selected' "pkg-v1.0.1~git20261209.$id.deb"
export PACKAGE_TAG=v9
check 'selected tag is not on the commit' 'fail: not a tag of this commit'
unset PACKAGE_TAG

git commit -q --allow-empty -m two
id=$(git rev-parse HEAD | cut -c1-12)
check 'ancestor tag is not used' "pkg~git20261209.$id.deb"
git tag release/2
check 'tag with a slash' 'fail: slash'

mkdir inner
cd inner
check 'directory inside another repository' 'fail: not at the top'

repo sha256 --object-format=sha256
check 'SHA-256 repository' "pkg~git20261209.$id.deb"

repo super
git -c protocol.file.allow=always submodule --quiet add "$work/basic" sub
git commit -q -m sub
id=$(git rev-parse HEAD | cut -c1-12)
git config submodule.sub.ignore all
check 'clean submodule' "pkg~git20261209.$id.deb"
echo changed >sub/file
check 'changed submodule' "pkg~git20261209.$id.dirty.deb"

mkdir "$work/plain"
cd "$work/plain"
check 'no Git metadata' 'fail: no Git metadata'
git init -q
check 'no commit' 'fail: no commit'

echo "package-name: $((count - failed)) of $count checks passed"
[ "$failed" -eq 0 ]
