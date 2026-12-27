"""PyCryptodome Padding 垫片。"""


def pad(data, block_size, style="pkcs7"):
    if isinstance(data, str):
        data = data.encode("utf-8")
    data = bytes(data)
    block_size = int(block_size)
    count = block_size - (len(data) % block_size)
    return data + bytes([count]) * count


def unpad(data, block_size, style="pkcs7"):
    if isinstance(data, str):
        data = data.encode("utf-8")
    data = bytes(data)
    block_size = int(block_size)
    if not data:
        raise ValueError("input is not padded")
    count = data[-1]
    if count < 1 or count > block_size or count > len(data):
        raise ValueError("invalid padding")
    return data[:-count]
