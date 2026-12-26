#!/usr/bin/env bash
# No file of the code is longer than 500 lines.
set -euo pipefail
cd "$(dirname "$0")/../.."

status=0
while IFS= read -r file; do
  lines=$(wc -l <"$file")
  if [ "$lines" -gt 500 ]; then
    echo "$file: $lines lines, more than 500"
    status=1
  fi
done < <(find src tests -name '*.rs' | sort)

if [ "$status" -eq 0 ]; then
  echo "no file of the code is longer than 500 lines"
fi
exit "$status"
