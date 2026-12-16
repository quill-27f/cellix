#!/bin/sh
# The native account checks only. An actual launch records its name and waits.
if [ -f "$HOME/slow" ] && { [ "$1" = auth ] || [ "$1" = app-server ]; }; then sleep 6; fi
case "$1" in
    auth)
        test "$2" = status || exit 1
        printf '%s\n' '{"loggedIn":true,"authMethod":"claude.ai"}'
        exit 0 ;;
    app-server)
        read -r line || exit 1
        printf '%s\n' '{"id":0,"result":{"userAgent":"local"}}'
        read -r line && read -r line || exit 1
        printf '%s\n' '{"id":1,"result":{"account":{"type":"chatgpt"}}}'
        while read -r line; do :; done
        exit 0 ;;
esac
echo "$(basename "$0") $CELLIX_NAME" >> "$HOME/leads"
touch "$HOME/ready"
echo "Ready $CELLIX_NAME"
while [ -d "$HOME" ] && [ ! -e "$HOME/done" ]; do sleep 0.1; done
