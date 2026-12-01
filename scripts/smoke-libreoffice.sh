#!/usr/bin/env bash
# Opens documents in LibreOffice (headless PDF conversion) to catch files that
# are schema-valid but that an office application still refuses to open.
#
#   scripts/smoke-libreoffice.sh                 # files written by the examples
#   scripts/smoke-libreoffice.sh <file|dir>...   # given files, or every docx/xlsx/pptx in a directory
#
# SOFFICE names the LibreOffice binary (default: soffice). A file passes when
# the conversion exits with status 0 and writes a non-empty PDF.
set -euo pipefail
cd "$(dirname "$0")/.."

soffice="${SOFFICE:-soffice}"
if ! command -v "$soffice" >/dev/null 2>&1; then
  echo "smoke: $soffice not found (install LibreOffice or set SOFFICE)" >&2
  exit 2
fi

files=()
if [[ $# -eq 0 ]]; then
  out=target/smoke
  rm -rf "$out" && mkdir -p "$out"
  cargo run -q -p openxml --example all_formats -- "$out"
  cargo run -q -p openxml-docx --example create_report -- "$out/report.docx"
  cargo run -q -p openxml-xlsx --example create_workbook -- "$out/workbook.xlsx"
  cargo run -q -p openxml-xlsx --example chart_workbook -- "$out/chart.xlsx"
  cargo run -q -p openxml-pptx --example create_deck -- "$out/deck.pptx"
  cargo run -q -p openxml-pptx --example chart_deck -- "$out/charts.pptx"
  set -- "$out"
fi
for arg in "$@"; do
  if [[ -d "$arg" ]]; then
    while IFS= read -r f; do files+=("$f"); done < <(find "$arg" -maxdepth 1 -type f \( -name '*.docx' -o -name '*.xlsx' -o -name '*.pptx' \) | sort)
  elif [[ -f "$arg" ]]; then
    files+=("$arg")
  else
    echo "smoke: no such file or directory: $arg" >&2
    exit 2
  fi
done
if [[ ${#files[@]} -eq 0 ]]; then
  echo "smoke: no documents to check" >&2
  exit 2
fi

pdfs="$(mktemp -d)"
trap 'rm -rf "$pdfs"' EXIT
failed=0
for f in "${files[@]}"; do
  name="$(basename "$f")"
  pdf="$pdfs/${name%.*}.pdf"
  # A private profile keeps runs independent of any LibreOffice already open.
  if ! "$soffice" --headless --norestore "-env:UserInstallation=file://$pdfs/profile" \
      --convert-to pdf --outdir "$pdfs" "$f" >"$pdfs/log" 2>&1; then
    echo "FAIL $f: LibreOffice exited with an error"
    sed 's/^/     /' "$pdfs/log"
    failed=$((failed + 1))
  elif [[ ! -s "$pdf" ]]; then
    echo "FAIL $f: no PDF written"
    sed 's/^/     /' "$pdfs/log"
    failed=$((failed + 1))
  else
    echo "ok   $f"
  fi
done
echo "${#files[@]} documents, $failed failed"
[[ $failed -eq 0 ]]
