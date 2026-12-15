#!/bin/sh
set -eu
cd "$(dirname "$0")"
if [ "$#" -eq 0 ]; then
    set -- assembleDebug testDebugUnitTest lintDebug
fi
exec gradle "$@"
