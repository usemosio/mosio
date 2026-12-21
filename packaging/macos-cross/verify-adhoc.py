#!/usr/bin/env python3
"""Check the ad-hoc code signature of thin Mach-O binaries, on any OS.

    python3 packaging/macos-cross/verify-adhoc.py BINARY...

What Apple silicon checks before it runs a binary with an ad-hoc signature: every page of the file up to the
signature is hashed in the signature's code directory, and the hashes match. This recomputes each code directory's page
hashes (and the requirements slot) and fails on any mismatch, a missing signature or one that does not cover the whole
file. `rcodesign verify` cannot do this today: it rejects every ad-hoc signature, Apple's own included. The real Mac
proof (`codesign --verify --strict`) stays in CI's Mac jobs; this is the check a Linux build can make.
"""
import hashlib
import struct
import sys

LC_CODE_SIGNATURE = 0x1D
CSMAGIC_EMBEDDED_SIGNATURE = 0xFADE0CC0
CSMAGIC_CODEDIRECTORY = 0xFADE0C02
CSSLOT_CODEDIRECTORY = 0
CSSLOT_REQUIREMENTS = 2
CSSLOT_ALTERNATE_CODEDIRECTORIES = 0x1000
CS_ADHOC = 0x2
HASHES = {1: hashlib.sha1, 2: hashlib.sha256}


def verify(path):
    b = open(path, "rb").read()
    magic, _, _, _, ncmds, _, _, _ = struct.unpack_from("<IiiIIIII", b, 0)
    if magic != 0xFEEDFACF:
        return f"not a thin 64-bit Mach-O (magic {magic:#x})"
    off, sig = 32, None
    for _ in range(ncmds):
        cmd, size = struct.unpack_from("<II", b, off)
        if cmd == LC_CODE_SIGNATURE:
            sig = struct.unpack_from("<II", b, off + 8)
        off += size
    if not sig:
        return "no code signature"
    dataoff, datasize = sig
    sb = b[dataoff:dataoff + datasize]
    smagic, _, count = struct.unpack_from(">III", sb, 0)
    if smagic != CSMAGIC_EMBEDDED_SIGNATURE:
        return f"bad signature superblob magic {smagic:#x}"
    blobs = dict(struct.unpack_from(">II", sb, 12 + 8 * i) for i in range(count))
    cds = [o for t, o in blobs.items() if t == CSSLOT_CODEDIRECTORY or CSSLOT_ALTERNATE_CODEDIRECTORIES <= t < 0x1005]
    if not cds:
        return "no code directory"
    checked = 0
    for o in cds:
        cmagic, _, version, flags, hash_off, _, n_special, n_code, code_limit, hash_size, hash_type, _, page_log = (
            struct.unpack_from(">IIIIIIIIIBBBB", sb, o))
        if cmagic != CSMAGIC_CODEDIRECTORY:
            return f"bad code directory magic {cmagic:#x}"
        if not flags & CS_ADHOC:
            return f"code directory flags {flags:#x}: not ad hoc"
        if version >= 0x20300:
            code_limit64 = struct.unpack_from(">Q", sb, o + 56)[0]
            code_limit = code_limit64 or code_limit
        if code_limit != dataoff:
            return f"signature covers {code_limit} bytes, the code runs to {dataoff}"
        h = HASHES.get(hash_type)
        if not h:
            return f"unknown hash type {hash_type}"
        page = 1 << page_log
        if n_code != (code_limit + page - 1) // page:
            return f"{n_code} page hashes for {code_limit} bytes"
        for i in range(n_code):
            want = sb[o + hash_off + i * hash_size: o + hash_off + (i + 1) * hash_size]
            if h(b[i * page:min((i + 1) * page, code_limit)]).digest()[:hash_size] != want:
                return f"page {i} hash mismatch"
        if CSSLOT_REQUIREMENTS in blobs and n_special >= CSSLOT_REQUIREMENTS:
            ro = blobs[CSSLOT_REQUIREMENTS]
            rlen = struct.unpack_from(">I", sb, ro + 4)[0]
            want = sb[o + hash_off - CSSLOT_REQUIREMENTS * hash_size: o + hash_off - (CSSLOT_REQUIREMENTS - 1) * hash_size]
            if h(sb[ro:ro + rlen]).digest()[:hash_size] != want:
                return "requirements hash mismatch"
        checked += 1
    return f"ok: ad hoc, {checked} code director{'y' if checked == 1 else 'ies'}"


def main(paths):
    bad = 0
    for p in paths:
        r = verify(p)
        print(f"{p}: {r}")
        bad += not r.startswith("ok")
    return 1 if bad else 0


if __name__ == "__main__":
    if len(sys.argv) < 2:
        sys.exit(__doc__)
    sys.exit(main(sys.argv[1:]))
