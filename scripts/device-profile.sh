#!/bin/sh
# scripts/device-profile.sh HOST [SECONDS]: installs the newest lite package
# from dist/ on a Gizlet OS handheld, plays room 1 with the autopilot as it
# is and once without each part, and prints the profile of each run.
#
# Needs ssh access as root (a key avoids a password per step). The Launcher
# starts the game with no environment, so each run's settings go to dev.env
# in the game's save folder and the profile comes back from there.
set -eu
host=${1:?usage: scripts/device-profile.sh HOST [SECONDS]}
secs=${2:-20}
id=io.gizlet.overeaten
pkg=$(ls -t dist/$id-*-lite.gzl 2>/dev/null | head -n 1)
[ -n "$pkg" ] || { echo "no package in dist/; run scripts/package.sh" >&2; exit 1; }
target=root@$host
# Over ssh rather than scp: Gizlet OS has no SFTP server.
ssh "$target" "cat > /tmp/$id.gzl" < "$pkg"
ssh "$target" "gizlet install /tmp/$id.gzl && rm -f /tmp/$id.gzl"
saves=$(ssh "$target" "for p in /data/device/packages /opt/gizlet; do [ -d \$p/apps/$id ] && { echo \$p/saves/$id; break; }; done")
[ -n "$saves" ] || { echo "cannot find $id on $host" >&2; exit 1; }

# The runs' settings would make every later Launcher start an autopilot run,
# so put back what dev.env held before, however the script ends.
backup=$saves/dev.env.before-profile
ssh "$target" "mkdir -p $saves && if [ -f $saves/dev.env ] && [ ! -f $backup ]; then cp $saves/dev.env $backup; fi"
cleanup() {
    ssh "$target" "rm -f $saves/profile.txt; if [ -f $backup ]; then mv $backup $saves/dev.env; else rm -f $saves/dev.env; fi" || true
}
trap cleanup EXIT
trap 'exit 130' INT TERM HUP

run() {
    label=$1
    shift
    {
        echo "OVEREATEN_PLAY=1"
        echo "OVEREATEN_AUTOPILOT=1"
        echo "OVEREATEN_SECONDS=$secs"
        echo "OVEREATEN_BATCH=251"
        echo "OVEREATEN_PROFILE_FILE=$saves/profile.txt"
        for kv in "$@"; do echo "$kv"; done
    } | ssh "$target" "mkdir -p $saves && cat > $saves/dev.env && rm -f $saves/profile.txt && gizlet start $id >/dev/null"
    # Loading takes a few seconds; then wait for the game to quit by itself.
    sleep $((secs + 12))
    printf '%-22s %s\n' "$label" "$(ssh "$target" "tail -n 1 $saves/profile.txt 2>/dev/null" || echo '-')"
}

run all OVEREATEN_PROFILE=2
for part in hud stats outside room shadows plates outline chef lights 3d; do
    run "no $part" OVEREATEN_PROFILE=2 "OVEREATEN_SKIP=$part"
done
run stages OVEREATEN_PROFILE=1
