#!/usr/bin/env python3
"""Write the link-only framework stubs of the macOS cross build (scripts/macos-cross-build.sh) into DIR.

    python3 packaging/macos-cross/gen-frameworks.py DIR

A .tbd ("text-based dylib") names a library's install path, versions and exported symbols, and nothing else: it is
what a linker needs to record "this symbol comes from that framework" in a Mach-O binary. At run time macOS's own
framework answers. These stubs are written here from the symbol names the release binaries import (the same names the
Rust -sys crates and ggml declare); no Apple SDK file is used. Install names and versions match what the Mac-built
v0.1.0 binaries record.

A new import (say, one more CoreFoundation call in a dependency) fails the cross link with `undefined symbol: _Name`:
add the name to the list below.
"""
import os
import sys

FRAMEWORKS = {
    "CoreFoundation": {
        "current": "5026.5.4",
        "compat": "150",
        "symbols": [
            "_CFArrayCreate", "_CFArrayGetCount", "_CFArrayGetValueAtIndex", "_CFDataCreate", "_CFDataGetBytePtr",
            "_CFDataGetLength", "_CFDictionaryGetValueIfPresent", "_CFEqual", "_CFGetTypeID", "_CFNumberGetValue",
            "_CFRelease", "_CFRetain", "_CFStringCreateWithBytes", "_CFStringCreateWithBytesNoCopy",
            "_CFStringGetBytes", "_CFStringGetCStringPtr", "_CFStringGetLength", "_CFStringGetTypeID",
            "_kCFAllocatorDefault", "_kCFAllocatorNull", "_kCFTypeArrayCallBacks", "_kCFTypeDictionaryKeyCallBacks",
            "_kCFTypeDictionaryValueCallBacks",
        ],
    },
    "Security": {
        "current": "61901.120.67",
        "compat": "1",
        "symbols": [
            "_SecCertificateCopyData", "_SecCopyErrorMessageString", "_SecTrustSettingsCopyCertificates",
            "_SecTrustSettingsCopyTrustSettings",
        ],
    },
    "Accelerate": {
        "current": "4",
        "compat": "1",
        # _dgemm_: never called by the binaries; CMake's FindBLAS (BLA_VENDOR Apple) test-links a call to it
        "symbols": [
            "_dgemm_",
            "_cblas_sgemm", "_cblas_sgemm$NEWLAPACK$ILP64", "_vDSP_maxv", "_vDSP_measqv", "_vDSP_sve", "_vDSP_vadd", "_vDSP_vdiv",
            "_vDSP_vmul", "_vDSP_vsadd", "_vDSP_vsmsa", "_vDSP_vsmul", "_vDSP_vsub", "_vvexpf",
        ],
    },
}

TARGETS = "[ x86_64-macos, arm64-macos ]"


def tbd(name, fw):
    syms = ", ".join(f"'{s}'" for s in sorted(fw["symbols"]))
    return (
        "--- !tapi-tbd\n"
        "tbd-version:     4\n"
        f"targets:         {TARGETS}\n"
        f"install-name:    '/System/Library/Frameworks/{name}.framework/Versions/A/{name}'\n"
        f"current-version: {fw['current']}\n"
        f"compatibility-version: {fw['compat']}\n"
        "exports:\n"
        f"  - targets:     {TARGETS}\n"
        f"    symbols:     [ {syms} ]\n"
        "...\n"
    )


def main(out):
    for name, fw in FRAMEWORKS.items():
        d = os.path.join(out, f"{name}.framework")
        os.makedirs(d, exist_ok=True)
        with open(os.path.join(d, f"{name}.tbd"), "w") as f:
            f.write(tbd(name, fw))


if __name__ == "__main__":
    if len(sys.argv) != 2:
        sys.exit(__doc__)
    main(sys.argv[1])
