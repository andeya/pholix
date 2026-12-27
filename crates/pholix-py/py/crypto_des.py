"""PyCryptodome DES/DES3 垫片。"""

import base64
import json
import pholix_shim

MODE_ECB = 1
MODE_CBC = 2


def _bytes(value):
    if isinstance(value, str):
        return value.encode("utf-8")
    return bytes(value)


class _Cipher:
    def __init__(self, algorithm, key, mode, iv):
        self._algorithm = algorithm
        self._key = _bytes(key)
        self._mode = int(mode)
        self._iv = b"" if iv is None else _bytes(iv)

    def _run(self, encrypt, data):
        reply = json.loads(pholix_shim.crypto_crypt(
            self._algorithm, self._mode, encrypt,
            base64.b64encode(_bytes(data)).decode("ascii"),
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


class DES:
    MODE_ECB = MODE_ECB
    MODE_CBC = MODE_CBC

    @staticmethod
    def new(key, mode, *args, **kwargs):
        iv = kwargs.get("iv")
        if iv is None and args:
            iv = args[0]
        return _Cipher("des", key, mode, iv)


class DES3:
    MODE_ECB = MODE_ECB
    MODE_CBC = MODE_CBC

    @staticmethod
    def new(key, mode, *args, **kwargs):
        iv = kwargs.get("iv")
        if iv is None and args:
            iv = args[0]
        return _Cipher("des3", key, mode, iv)


def new(key, mode, *args, **kwargs):
    return DES.new(key, mode, *args, **kwargs)
