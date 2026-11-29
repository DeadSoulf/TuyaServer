#!/bin/sh
# Offline, isolated executable update and rollback. Never manages production services.
set -eu
umask 077
die(){ printf '%s\n' "$*" >&2; exit 1; }
[ "$#" -ge 2 ] || die "Usage: sh pilot-update.sh install <rust-update-pilot> <signed-release-dir> <trusted-key> | rollback <rust-update-pilot>"
action=$1; root=$2
[ "${root##*/}" = rust-update-pilot ] || die "Explicit private update pilot required"
private_dir(){
  [ -d "$1" ] && [ ! -L "$1" ] && [ "$(stat -c %u "$1")" = "$(id -u)" ] && [ "$(stat -c %a "$1")" = 700 ]
}
private_file(){
  [ -f "$1" ] && [ ! -L "$1" ] && [ "$(stat -c %u "$1")" = "$(id -u)" ] && [ "$(stat -c %h "$1")" = 1 ] &&
  case "$(stat -c %a "$1")" in 600|700) true;; *) false;; esac
}
private_dir "$root" || die "Unsafe pilot directory"
root=$(cd "$root" && pwd -P)
# Do not share the DB with a native controller during maintenance. The directory
# is a separate, offline test workspace; do not launch any service from it.
[ ! -L "$root/rust-controller.lock" ] || die "Unsafe lock"
exec 9>"$root/rust-controller.lock"
flock -n 9 || die "Pilot busy"
current="$root/tuyaserver-core"; previous="$root/tuyaserver-core.previous"; db="$root/rust-pilot.sqlite"
private_file "$current" && [ -x "$current" ] && private_file "$db" || die "Missing private pilot executable/database"
stage=$(mktemp -d "$root/.update.XXXXXXXX")
trap 'rm -rf -- "$stage"' EXIT
trap 'exit 130' HUP INT TERM
check(){
  env -i PATH=/usr/bin:/bin timeout 30s "$1" check "$db" >/dev/null
}
install_file(){
  # Copy to a new path in the same filesystem; flush data before atomic rename.
  cp -- "$1" "$stage/install"
  chmod 700 "$stage/install"
  sync -f "$stage/install"
  mv -T -- "$stage/install" "$current"
  sync -f "$root"
}
case "$action" in
install)
  [ "$#" = 4 ] || die "Expected signed release and trusted public key"
  release=$3; key=$4
  private_dir "$release" || die "Unsafe release directory"
  for f in manifest.json manifest.sig tuyaserver-core; do
    private_file "$release/$f" || die "Unsafe release file"
    cp -- "$release/$f" "$stage/$f"
  done
  [ -f "$key" ] && [ ! -L "$key" ] || die "Invalid trusted public key"
  # Verify the actual copied bytes using the currently installed executable.
  # The existing binary rejects downgrade/repeated versions.
  env -i PATH=/usr/bin:/bin timeout 30s "$current" verify-update "$stage" "$key"
  chmod 700 "$stage/tuyaserver-core"
  check "$stage/tuyaserver-core" || die "Candidate failed preflight"
  check "$current" || die "Current executable failed preflight"
  [ ! -e "$previous" ] && [ ! -L "$previous" ] || die "Previous rollback slot already exists"
  env -i PATH=/usr/bin:/bin timeout 45s "$current" backup "$db" "$stage/before.sqlite"
  # Preserve the DB copy as well as the prior executable. Never restore DB
  # automatically: future versions might migrate schema or add user data.
  [ ! -e "$root/before-update.sqlite" ] && [ ! -L "$root/before-update.sqlite" ] || die "Previous backup already exists"
  mv -T -- "$stage/before.sqlite" "$root/before-update.sqlite"
  cp -- "$current" "$stage/previous"; chmod 700 "$stage/previous"
  sync -f "$stage/previous"
  mv -T -- "$stage/previous" "$previous"; sync -f "$root"
  install_file "$stage/tuyaserver-core"
  if ! check "$current"; then install_file "$previous"; check "$current" || die "Rollback failed"; die "Candidate failed post-install; previous executable restored"; fi
  printf '%s\n' "Pilot update installed; rollback slot preserved"
  ;;
rollback)
  [ "$#" = 2 ] || die "Unexpected arguments"
  private_file "$previous" && [ -x "$previous" ] || die "No rollback executable"
  check "$previous" || die "Rollback executable failed preflight"
  install_file "$previous"
  check "$current" || die "Rollback health failed"
  printf '%s\n' "Pilot rollback verified; database not overwritten"
  ;;
*) die "Unsupported action";;
esac
