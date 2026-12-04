"""Invoke Certchip with public fixtures and an explicitly supplied test passphrase."""
import ctypes as c
import hashlib
import json
import os
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent
PASSWORD = "public-interop-example"
BEGIN = b"---BEGIN ENCRYPTED OTP TOKENS---"
END = b"---END ENCRYPTED OTP TOKENS---"


def main():
    action, *args = sys.argv[1:]
    fixture = args[1] if action == "decode" else action
    password = "Café 🔐 مرحبا" if fixture == "unicode" else PASSWORD
    # PasswordForm.Passphrase() returns a lowercase MD5 digest of the UTF-8 input.
    native_passphrase = hashlib.md5(password.encode("utf-8")).hexdigest().encode("ascii")
    default = Path(os.environ["ProgramFiles"]) / "Certchip" / "OTPKEY Authenticator" / "otpkey.dll"
    dll = c.CDLL(os.environ.get("MOTP_ORACLE_DLL", str(default)))
    dll.OTPKEY_SetCryptoKey.argtypes = [c.c_char_p, c.c_uint]
    common = [c.c_char_p, c.c_uint, c.POINTER(c.c_char_p), c.POINTER(c.c_uint), c.c_int]
    dll.OTPKEY_EncryptB64.argtypes = [*common, c.c_int]
    dll.OTPKEY_DecryptB64.argtypes = common
    if action == "decode":
        pem = Path(args[0]).read_bytes().strip()
        data = pem.removeprefix(BEGIN).removesuffix(END).strip()
        capacity = len(data) + 1
    else:
        records = json.loads((ROOT / "cases.json").read_text(encoding="utf-8"))
        data = json.dumps(records[action], ensure_ascii=True, separators=(",", ":")).encode()
        capacity = len(data) * 2 + 256
    output = c.create_string_buffer(capacity)
    pointer = c.cast(output, c.c_char_p)
    length = c.c_uint(len(output))
    assert dll.OTPKEY_SetCryptoKey(native_passphrase, len(native_passphrase)) == 0
    try:
        if action == "decode":
            assert dll.OTPKEY_DecryptB64(data, len(data), c.byref(pointer), c.byref(length), 1) == 0
            sys.stdout.buffer.write(pointer.value)
        else:
            assert dll.OTPKEY_EncryptB64(data, len(data), c.byref(pointer), c.byref(length), 1, 72) == 0
            sys.stdout.buffer.write(BEGIN + b"\n" + pointer.value.rstrip(b"\n") + b"\n" + END)
    finally:
        dll.OTPKEY_ReleaseCryptoKey()


if __name__ == "__main__":
    main()
