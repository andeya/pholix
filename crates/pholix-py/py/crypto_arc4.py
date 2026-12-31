"""Crypto.Cipher.ARC4 垫片：RC4 流加密，纯 Python 实现。"""


def _as_bytes(value):
    if isinstance(value, (bytes, bytearray)):
        return bytes(value)
    return str(value).encode("utf-8")


class ARC4Cipher:
    def __init__(self, key):
        key = _as_bytes(key)
        if not key:
            raise ValueError("ARC4 key must not be empty")
        state = list(range(256))
        j = 0
        for i in range(256):
            j = (j + state[i] + key[i % len(key)]) & 0xFF
            state[i], state[j] = state[j], state[i]
        self._state = state
        self._i = 0
        self._j = 0

    def encrypt(self, data):
        data = _as_bytes(data)
        state = self._state
        i, j = self._i, self._j
        out = bytearray()
        for byte in data:
            i = (i + 1) & 0xFF
            j = (j + state[i]) & 0xFF
            state[i], state[j] = state[j], state[i]
            out.append(byte ^ state[(state[i] + state[j]) & 0xFF])
        self._i, self._j = i, j
        return bytes(out)

    decrypt = encrypt


def new(key, *args, **kwargs):
    return ARC4Cipher(key)
