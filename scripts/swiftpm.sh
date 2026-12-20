#!/bin/bash

# Use the same build system and SDK for the build, binary path, and test runner.
configure_swiftpm() {
  swift_binary="$(xcrun --find swift)"
  sdk_directory="$(xcrun --sdk "${SDKROOT:-macosx}" --show-sdk-path)"
  developer_directory="${DEVELOPER_DIR:-$(xcode-select -p)}"

  # Some Command Line Tools SDKs omit SwiftUIMacros. The installed macOS 26
  # SDK can build this app with those tools. Honor an explicit SDKROOT first.
  if [[ -z "${SDKROOT:-}" && "$developer_directory" == */CommandLineTools ]]; then
    local sdk_version sdk_major toolchain_usr candidate fallback_found
    sdk_version="$(xcrun --sdk "$sdk_directory" --show-sdk-version)"
    sdk_major="${sdk_version%%.*}"
    toolchain_usr="$(cd "$(dirname "$swift_binary")/.." && pwd)"
    if [[ "$sdk_major" =~ ^[0-9]+$ ]] && (( sdk_major >= 27 )) && \
      [[ ! -e "$toolchain_usr/lib/swift/host/plugins/libSwiftUIMacros.dylib" ]]; then
      fallback_found=false
      for candidate in "$developer_directory/SDKs/MacOSX26.sdk" "$developer_directory"/SDKs/MacOSX26.*.sdk; do
        if [[ -d "$candidate" ]]; then
          sdk_directory="$candidate"
          fallback_found=true
          echo "Using $sdk_directory because these Command Line Tools lack SwiftUIMacros." >&2
          break
        fi
      done
      if [[ "$fallback_found" == false ]]; then
        echo "Warning: SwiftUIMacros and the macOS 26 SDK are unavailable. Consider selecting full Xcode or setting SDKROOT." >&2
      fi
    fi
  fi
}

swiftpm_build() {
  # The native backend also produces the object files used by test-swift.sh.
  "$swift_binary" build --build-system native --sdk "$sdk_directory" "$@"
}
