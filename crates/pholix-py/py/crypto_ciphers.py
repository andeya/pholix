"""cryptography Cipher 垫片：封装 pholix_shim.crypto_crypt。"""

import base64
import json
import pholix_shim


def _bytes(value):
    if isinstance(value, str):
        return value.encode("utf-8")
    return bytes(value)


class _Context:
    def __init__(self, algorithm, mode, encrypt):
        self._algorithm = algorithm
        self._mode = mode
        self._encrypt = encrypt

    def _run(self, data):
        key = self._algorithm.key
        name = getattr(self._algorithm, "mode_name", "aes")
        iv = self._mode.iv if getattr(self._mode, "iv", None) is not None else b""
        reply = json.loads(pholix_shim.crypto_crypt(
            name, int(self._mode.mode), self._encrypt,
            base64.b64encode(_bytes(data)).decode("ascii"),
            base64.b64encode(_bytes(key)).decode("ascii"),
            base64.b64encode(_bytes(iv)).decode("ascii") if iv else "",
        ))
        if reply.get("err"):
            raise ValueError(reply["err"])
        return base64.b64decode(reply.get("ok") or "")

    def update(self, data):
        return self._run(data)

    def finalize(self):
        return b""


class _Cipher:
    def __init__(self, algorithm, mode):
        self._algorithm = algorithm
        self._mode = mode

    def encryptor(self):
        return _Context(self._algorithm, self._mode, True)

    def decryptor(self):
        return _Context(self._algorithm, self._mode, False)


Cipher = _Cipher
