#!/bin/bash
set -euo pipefail
repo_root="$(cd "$(dirname "$0")/.." && pwd)"
cd "$repo_root/macos"
developer_directory="$(xcode-select -p)"
swift_binary="$(xcrun --find swift)"
swiftc_binary="$(xcrun --find swiftc)"
toolchain_usr="$(cd "$(dirname "$swift_binary")/.." && pwd)"
sdk_directory="$(xcrun --sdk macosx --show-sdk-path)"
target_architecture="$(uname -m)"
framework_directory=""
for candidate in \
  "$developer_directory/Library/Developer/Frameworks" \
  "$developer_directory/Platforms/MacOSX.platform/Developer/Library/Frameworks" \
  "$toolchain_usr/../Library/Developer/Frameworks"; do
  if [[ -d "$candidate/Testing.framework" ]]; then framework_directory="$candidate"; break; fi
done
if [[ -z "$framework_directory" ]]; then
  echo "Swift Testing.framework is unavailable in the selected developer tools." >&2
  exit 2
fi
plugin_directory="$toolchain_usr/lib/swift/host/plugins/testing"
if [[ ! -d "$plugin_directory" ]]; then echo "Swift Testing macro plugin is unavailable: $plugin_directory" >&2; exit 2; fi
"$swift_binary" build
bin_path="$("$swift_binary" build --show-bin-path)"
"$swiftc_binary" -parse-as-library -enable-testing -module-name SortaStandaloneTests \
  -target "$target_architecture-apple-macosx14.0" -sdk "$sdk_directory" \
  -plugin-path "$plugin_directory" -I "$bin_path/Modules" \
  -F "$framework_directory" -framework Testing \
  -Xlinker -rpath -Xlinker "$framework_directory" \
  -Xlinker -rpath -Xlinker "${framework_directory%/Frameworks}/usr/lib" \
  Tests/SortaKitTests/*.swift TestRunner.swift "$bin_path"/SortaKit.build/*.o \
  -o "$bin_path/SortaSwiftTests"
"$bin_path/SortaSwiftTests" "$@"
