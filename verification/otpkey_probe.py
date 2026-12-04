"""Expose the installed DLL's result for published synthetic OTP test keys."""
import base64
import ctypes
import os
import sys
from pathlib import Path

KEYS = {
    1: b"12345678901234567890",
    256: b"12345678901234567890123456789012",
    512: b"1234567890123456789012345678901234567890123456789012345678901234",
}


def main():
    kind, algorithm, digits, period, factor = sys.argv[1:]
    algorithm, digits, period, factor = map(int, (algorithm, digits, period, factor))
    default = Path(os.environ["ProgramFiles"]) / "Certchip" / "OTPKEY Authenticator" / "otpkey.dll"
    dll = ctypes.CDLL(os.environ.get("MOTP_ORACLE_DLL", str(default)))
    key = base64.b32encode(KEYS[algorithm]).rstrip(b"=")
    output = ctypes.create_string_buffer(128)
    result = ctypes.cast(output, ctypes.c_char_p)
    signature = [ctypes.c_char_p, ctypes.c_int, ctypes.c_int]
    args = [key, algorithm, digits]
    match kind:
        case "hotp":
            function = dll.OTPKEY_HotpCode
        case "totp":
            function = dll.OTPKEY_TotpCodeForTime
            signature.append(ctypes.c_int)
            args.append(period)
        case _:
            raise ValueError("Unknown OTP mode")
    function.argtypes = [*signature, ctypes.c_int64, ctypes.POINTER(ctypes.c_char_p)]
    function.restype = ctypes.c_int
    if function(*args, factor, ctypes.byref(result)) != 1 or not result.value:
        raise RuntimeError("The installed OTP library did not return a code.")
    print(result.value.decode("ascii"))


if __name__ == "__main__":
    main()
