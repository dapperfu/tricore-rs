#!/bin/sh
# Names a package after the commit it is built from. Run it at the top of the
# repository.
#
#   package-name.sh file STEM EXT       STEM[-TAG]~gitDATE.COMMIT[.dirty].EXT
#   package-name.sh version UPSTREAM    UPSTREAM~gitDATE.COMMIT[.dirty]
#
# PACKAGE_TAG selects the tag when several are on the commit.
#
# Rationale: .rules/claude/packaging.md defines the name. Only tags on the exact
# commit count, so git describe is not used.
# Requirements: None
# Plans: 33@plans/20270101_014653_deb-and-windows-packages.md
set -eu

fail() {
    echo "package-name: $*" >&2
    exit 1
}

usage='usage: package-name.sh file STEM EXT | version UPSTREAM'
case "${1-}:$#" in
    file:3 | version:2) ;;
    *) fail "$usage" ;;
esac

# A prefix means that this directory only lies inside some other repository.
prefix=$(git rev-parse --show-prefix) || fail 'no Git metadata, so the package cannot be named'
[ -z "$prefix" ] || fail 'not at the top of a Git repository'

commit=$(git rev-parse --verify 'HEAD^{commit}') || fail 'the repository has no commit'
commit=$(printf %.12s "$commit")
date=$(TZ=UTC0 git log -1 --no-show-signature --date=format-local:%Y%m%d --format=%cd HEAD)

# Assigned first, so that a failing git status stops the script.
changes=$(git status --porcelain --untracked-files=normal --ignore-submodules=none)
stamp="~git$date.$commit${changes:+.dirty}"

if [ "$1" = version ]; then
    echo "$2$stamp"
    exit
fi

tags=$(git tag --points-at HEAD)
tag=${PACKAGE_TAG-}
if [ -n "$tag" ]; then
    printf '%s\n' "$tags" | grep -Fqx -e "$tag" || fail "PACKAGE_TAG=$tag is not a tag of this commit"
else
    [ "$(printf '%s\n' "$tags" | wc -l)" -eq 1 ] ||
        fail "several tags are on this commit, set PACKAGE_TAG to one of:" $tags
    tag=$tags
fi
case "$tag" in
    */*) fail "tag $tag has a slash and cannot be in a file name" ;;
esac

echo "$2${tag:+-$tag}$stamp.$3"
