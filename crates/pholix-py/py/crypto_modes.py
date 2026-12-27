class CBC:
    mode = 2

    def __init__(self, iv):
        self.iv = bytes(iv) if not isinstance(iv, str) else iv.encode("utf-8")


class ECB:
    mode = 1

    def __init__(self):
        self.iv = None


class CFB:
    mode = 3

    def __init__(self, iv):
        self.iv = bytes(iv) if not isinstance(iv, str) else iv.encode("utf-8")


class OFB:
    mode = 5

    def __init__(self, iv):
        self.iv = bytes(iv) if not isinstance(iv, str) else iv.encode("utf-8")
