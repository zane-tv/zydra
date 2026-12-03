#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "$0")" && pwd)"
SRC_DIR="$ROOT_DIR/src"
OUT_DIR="$ROOT_DIR/build"
CLASSES_DIR="$OUT_DIR/classes"
JAR_PATH="$OUT_DIR/zydra-android-framework.jar"

if [[ ! -x "${JAVA_HOME:-}/bin/javac" ]]; then
  if [[ -x "/opt/homebrew/opt/openjdk/libexec/openjdk.jdk/Contents/Home/bin/javac" ]]; then
    export JAVA_HOME="/opt/homebrew/opt/openjdk/libexec/openjdk.jdk/Contents/Home"
  elif [[ -x "/usr/local/opt/openjdk/libexec/openjdk.jdk/Contents/Home/bin/javac" ]]; then
    export JAVA_HOME="/usr/local/opt/openjdk/libexec/openjdk.jdk/Contents/Home"
  elif /usr/libexec/java_home >/dev/null 2>&1; then
    export JAVA_HOME="$(/usr/libexec/java_home)"
  fi
fi

JAVAC="${JAVA_HOME:+$JAVA_HOME/bin/}javac"
JAR="${JAVA_HOME:+$JAVA_HOME/bin/}jar"

rm -rf "$CLASSES_DIR"
mkdir -p "$CLASSES_DIR"

# Find optional host Android SDK android.jar ONLY as a compile-time fallback for
# unimplemented niche platform types in method signatures.
ANDROID_JAR=""
for candidate in \
  "${ANDROID_HOME:-}/platforms/android-35/android.jar" \
  "${ANDROID_HOME:-}/platforms/android-34/android.jar" \
  "$HOME/Library/Android/sdk/platforms/android-35/android.jar" \
  "$HOME/Library/Android/sdk/platforms/android-34/android.jar"; do
  if [[ -f "$candidate" ]]; then
    ANDROID_JAR="$candidate"
    break
  fi
done

SOURCES_FILE="$OUT_DIR/sources.txt"
find "$SRC_DIR" -name "*.java" | sort > "$SOURCES_FILE"

CP_ARGS=()
if [[ -n "$ANDROID_JAR" ]]; then
  CP_ARGS=(-cp "$ANDROID_JAR")
fi

"$JAVAC" \
  --release 21 \
  -Xlint:none \
  -encoding UTF-8 \
  "${CP_ARGS[@]}" \
  -d "$CLASSES_DIR" \
  @"$SOURCES_FILE"

"$JAR" cf "$JAR_PATH" -C "$CLASSES_DIR" .
echo "Built $JAR_PATH ($(du -h "$JAR_PATH" | awk '{print $1}'))"
