#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd "${SCRIPT_DIR}/.." && pwd)"
MODELS_DIR="${REPO_ROOT}/src-tauri/resources/models"
BASE_URL="https://huggingface.co/TelegramMessenger/TinyASR/resolve/main/models"

FORCE=0
if [[ "${1:-}" == "--force" ]]; then
  FORCE=1
fi

mkdir -p "${MODELS_DIR}"

# Model files required for TinyCaptions (v10):
#   filename:expected_gz_bytes:expected_unpacked_sha256
MODELS=(
  "en-ru-uk.tzf:33400935:78ab8bfdf294829dcc804ec9403283bb9ce4e69483ea59812c49ea5934b7ee69"
  "silero_vad.onnx:1936861:f6f4407b41e05e277e7f5cfd9b9ae957b1dfe763c6076a934734c0b448e09b31"
  "tinypar.tpar:714826:0a1d94dd4580a67ba3a38946ff66681e2640bf02e411604410a12b6103896ac9"
)

sha256_file() {
  if command -v shasum >/dev/null 2>&1; then
    shasum -a 256 "$1" | awk '{print $1}'
  elif command -v sha256sum >/dev/null 2>&1; then
    sha256sum "$1" | awk '{print $1}'
  else
    echo "[fetch-models] ERROR: Neither shasum nor sha256sum is available" >&2
    exit 1
  fi
}

fetch_model() {
  local filename="$1"
  local expected_gz_bytes="$2"
  local expected_sha256="$3"
  local dest="${MODELS_DIR}/${filename}"
  local tmp_gz="${dest}.gz.tmp"
  local tmp_out="${dest}.tmp"
  local url="${BASE_URL}/${filename}.gz"

  if [[ "${FORCE}" -eq 0 && -s "${dest}" ]]; then
    local existing_sha
    existing_sha="$(sha256_file "${dest}")"
    if [[ "${existing_sha}" == "${expected_sha256}" ]]; then
      echo "[fetch-models] Verified existing: ${filename}"
      return 0
    fi
    echo "[fetch-models] Checksum mismatch for existing ${filename}, re-downloading..."
  fi

  echo "[fetch-models] Downloading ${url}..."
  rm -f "${tmp_gz}" "${tmp_out}"
  curl -fL --retry 3 --retry-delay 2 -o "${tmp_gz}" "${url}"

  local actual_gz_bytes
  actual_gz_bytes="$(wc -c < "${tmp_gz}" | tr -d ' ')"
  if [[ "${actual_gz_bytes}" -ne "${expected_gz_bytes}" ]]; then
    rm -f "${tmp_gz}"
    echo "[fetch-models] ERROR: Size mismatch for ${filename}.gz (expected ${expected_gz_bytes}, got ${actual_gz_bytes})" >&2
    exit 1
  fi

  echo "[fetch-models] Verifying and unpacking ${filename}..."
  gzip -t "${tmp_gz}"
  gunzip -c "${tmp_gz}" > "${tmp_out}"
  rm -f "${tmp_gz}"

  local actual_sha
  actual_sha="$(sha256_file "${tmp_out}")"
  if [[ "${actual_sha}" != "${expected_sha256}" ]]; then
    rm -f "${tmp_out}"
    echo "[fetch-models] ERROR: SHA-256 mismatch for ${filename} (expected ${expected_sha256}, got ${actual_sha})" >&2
    exit 1
  fi

  mv "${tmp_out}" "${dest}"
  echo "[fetch-models] Ready: ${filename} ($(wc -c < "${dest}" | tr -d ' ') bytes)"
}

for entry in "${MODELS[@]}"; do
  IFS=':' read -r filename expected_gz_bytes expected_sha256 <<< "${entry}"
  fetch_model "${filename}" "${expected_gz_bytes}" "${expected_sha256}"
done

echo "[fetch-models] All TinyASR models are ready in ${MODELS_DIR}"
