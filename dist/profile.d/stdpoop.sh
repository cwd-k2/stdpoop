# stdpoop shell integration
# Loaded via /etc/profile.d/ on login shells.
#
# Provides:
#   stdpoop "message"       — write to /dev/stdpoop
#   stdpoop -t key=val msg  — write with tags
#
# To open fd 3 for a session:
#   exec 3>/dev/stdpoop

stdpoop() {
    [ -w /dev/stdpoop ] || return 0
    if [ "$1" = "-t" ] && [ -n "$2" ]; then
        shift
        printf '#[%s] %s\n' "$1" "$2" > /dev/stdpoop
    else
        printf '%s\n' "$*" > /dev/stdpoop
    fi
}
