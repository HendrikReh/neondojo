#!/bin/sh
# Compile and run the TachiAI reference oracle against the local BGBlitz
# install. Commands are read from stdin, JSON lines are written to stdout.
#   echo 'raw XGID=-b----E-C---eE---c-e----B-:0:0:1:00:0:0:0:0:10' | tools/tachiai-oracle/run.sh
set -eu

BGBLITZ_HOME=${BGBLITZ_HOME:-/Applications/BGBlitz}
APP="$BGBLITZ_HOME/Bgblitz.app/Contents/app"
JAVA="$BGBLITZ_HOME/Bgblitz.app/Contents/runtime/Contents/Home/bin/java"
CP="$APP/bgblitz.jar:$APP/res.jar:$APP/tools.jar:$APP/tools_jni.jar"
HERE=$(cd "$(dirname "$0")" && pwd)
OUT=${TACHIAI_ORACLE_BUILD:-$HERE/../../local-data/tachiai-oracle}

if [ ! -x "$JAVA" ]; then
    echo "BGBlitz runtime not found at $JAVA (set BGBLITZ_HOME)" >&2
    exit 1
fi
JAVAC=${JAVAC:-$(command -v javac || true)}
if [ -z "$JAVAC" ]; then
    echo "javac not found (BGBlitz ships no compiler; install a JDK >= 21)" >&2
    exit 1
fi

mkdir -p "$OUT"
if [ ! -f "$OUT/TachiOracle.class" ] || [ "$HERE/TachiOracle.java" -nt "$OUT/TachiOracle.class" ]; then
    "$JAVAC" --release 21 -nowarn -cp "$CP" -d "$OUT" "$HERE/TachiOracle.java"
fi

# BGBlitz writes log.txt into its working directory; keep it out of the app.
cd "$OUT"
exec "$JAVA" -Dapple.awt.UIElement=true -Xmx900m \
    -DBGB_SYSTEM_DIR="$BGBLITZ_HOME/system" \
    -Dlogback.configurationFile="$BGBLITZ_HOME/system/logback.xml" \
    --enable-preview --add-modules jdk.incubator.vector \
    -cp "$CP:$OUT" TachiOracle 2>/dev/null
