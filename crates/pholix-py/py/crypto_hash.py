"""PyCryptodome Hash 垫片（算法名由加载器替换）。"""

import base64
import pholix_shim


class _Hash:
    digest_size = 16
    name = "__ALGORITHM__"

    def __init__(self, data=b""):
        if isinstance(data, str):
            data = data.encode("utf-8")
        self._buffer = bytes(data)

    def update(self, data):
        if isinstance(data, str):
            data = data.encode("utf-8")
        self._buffer += bytes(data)
        return None

    def copy(self):
        clone = _Hash(self._buffer)
        return clone

    def digest(self):
        encoded = base64.b64encode(self._buffer).decode("ascii")
        return bytes.fromhex(pholix_shim.digest("__ALGORITHM__", encoded))

    def hexdigest(self):
        encoded = base64.b64encode(self._buffer).decode("ascii")
        return pholix_shim.digest("__ALGORITHM__", encoded)


def new(data=b""):
    return _Hash(data)
