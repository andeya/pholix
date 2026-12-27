"""PyCryptodome AES 垫片：块加密在 pholix_shim.crypto_crypt。"""

import base64
import json
import pholix_shim

MODE_ECB = 1
MODE_CBC = 2
MODE_CFB = 3
MODE_OFB = 5
MODE_CTR = 6
MODE_GCM = 11


def _bytes(value):
    if isinstance(value, str):
        return value.encode("utf-8")
    return bytes(value)


class _Cipher:
    def __init__(self, key, mode, iv):
        self._key = _bytes(key)
        self._mode = int(mode)
        self._iv = b"" if iv is None else _bytes(iv)

    def _run(self, encrypt, data):
        encoded = base64.b64encode(_bytes(data)).decode("ascii")
        reply = json.loads(pholix_shim.crypto_crypt(
            "aes", self._mode, encrypt, encoded,
            base64.b64encode(self._key).decode("ascii"),
            base64.b64encode(self._iv).decode("ascii") if self._iv else "",
        ))
        if reply.get("err"):
            raise ValueError(reply["err"])
        return base64.b64decode(reply.get("ok") or "")

    def encrypt(self, data):
        return self._run(True, data)

    def decrypt(self, data):
        return self._run(False, data)

    def update(self, data):
        return self._run(False, data)

    def digest(self):
        return b""


class AES:
    MODE_ECB = MODE_ECB
    MODE_CBC = MODE_CBC
    MODE_CFB = MODE_CFB
    MODE_OFB = MODE_OFB
    MODE_CTR = MODE_CTR
    MODE_GCM = MODE_GCM

    @staticmethod
    def new(key, mode, *args, **kwargs):
        iv = kwargs.get("iv")
        if iv is None and args:
            iv = args[0]
        return _Cipher(key, mode, iv)


def new(key, mode, *args, **kwargs):
    return AES.new(key, mode, *args, **kwargs)
