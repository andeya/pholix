class AES:
    mode_name = "aes"

    def __init__(self, key):
        self.key = bytes(key) if not isinstance(key, str) else key.encode("utf-8")


class TripleDES:
    mode_name = "des3"

    def __init__(self, key):
        self.key = bytes(key) if not isinstance(key, str) else key.encode("utf-8")


class ChaCha20:
    def __init__(self, key, nonce):
        raise NotImplementedError("ChaCha20 is not supported by the Rust shim")
