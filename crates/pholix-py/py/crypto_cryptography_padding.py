class PKCS7:
    def __init__(self, block_size):
        self.block_size = int(block_size)

    def padder(self):
        return _Padder(self.block_size)

    def unpadder(self):
        return _Unpadder(self.block_size)


class _Padder:
    def __init__(self, block_size):
        self.block_size = block_size
        self._buffer = b""

    def update(self, data):
        if isinstance(data, str):
            data = data.encode("utf-8")
        self._buffer += bytes(data)
        return b""

    def finalize(self):
        count = self.block_size - (len(self._buffer) % self.block_size)
        return self._buffer + bytes([count]) * count


class _Unpadder:
    def __init__(self, block_size):
        self.block_size = block_size
        self._buffer = b""

    def update(self, data):
        if isinstance(data, str):
            data = data.encode("utf-8")
        self._buffer += bytes(data)
        return b""

    def finalize(self):
        if not self._buffer:
            raise ValueError("input is not padded")
        count = self._buffer[-1]
        if count < 1 or count > self.block_size or count > len(self._buffer):
            raise ValueError("invalid padding")
        return self._buffer[:-count]
