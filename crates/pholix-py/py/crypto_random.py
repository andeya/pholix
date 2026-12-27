"""PyCryptodome Random 垫片。"""

import base64
import pholix_shim


def get_random_bytes(n, randfunc=None):
    return base64.b64decode(pholix_shim.random_bytes(int(n)))
