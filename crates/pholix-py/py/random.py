"""`random` 垫片：RustPython 冻结 stdlib 的 random 依赖 os.urandom，这里改用 Rust 侧随机源。

只覆盖插件常用面（random/randint/randrange/choice/choices/shuffle/sample/uniform/
getrandbits/randbytes 与 `Random` 类）；算法是 xorshift64*，不追求密码学强度。
"""

import base64

import pholix_shim

_MASK = (1 << 64) - 1
_DEFAULT_SEED = 0x9E3779B97F4A7C15


def _bytes(n):
    return base64.b64decode(pholix_shim.random_bytes(int(n)))


class Random:
    def __init__(self, x=None):
        self.seed(x)

    def seed(self, a=None, version=2):
        if a is None:
            self._state = int.from_bytes(_bytes(16), "big") & _MASK or _DEFAULT_SEED
        else:
            self._state = (int(a) ^ 0x5DEECE66D) & _MASK or _DEFAULT_SEED

    def _next(self):
        x = self._state
        x ^= (x << 13) & _MASK
        x ^= x >> 7
        x ^= (x << 17) & _MASK
        self._state = x & _MASK
        return self._state

    def random(self):
        return (self._next() >> 11) / float(1 << 53)

    def getrandbits(self, k):
        k = int(k)
        if k <= 0:
            raise ValueError("number of bits must be greater than zero")
        n = (k + 7) // 8
        return int.from_bytes(_bytes(n), "big") >> (n * 8 - k)

    def randbytes(self, n):
        return _bytes(n)

    def randrange(self, start, stop=None, step=1):
        if stop is None:
            start, stop = 0, int(start)
        else:
            start, stop = int(start), int(stop)
        step = int(step)
        if step == 1:
            width = stop - start
            if width <= 0:
                raise ValueError("empty range for randrange()")
            return start + self.getrandbits(max(width.bit_length(), 1)) % width
        values = range(start, stop, step)
        if len(values) == 0:
            raise ValueError("empty range for randrange()")
        return values[self.randrange(len(values))]

    def randint(self, a, b):
        return self.randrange(int(a), int(b) + 1)

    def choice(self, seq):
        return seq[self.randrange(len(seq))]

    def choices(self, population, weights=None, *, cum_weights=None, k=1):
        population = list(population)
        if weights is not None and cum_weights is not None:
            raise TypeError("Cannot specify both weights and cumulative weights")
        if weights is None and cum_weights is None:
            return [self.choice(population) for _ in range(int(k))]
        if cum_weights is None:
            total = 0
            cumulative = []
            for weight in weights:
                total += weight
                cumulative.append(total)
        else:
            cumulative = list(cum_weights)
            total = cumulative[-1]
        return [
            self.choice(population) if total <= 0 else
            population[_bisect(cumulative, self.random() * total)]
            for _ in range(int(k))
        ]

    def shuffle(self, x):
        for i in range(len(x) - 1, 0, -1):
            j = self.randrange(i + 1)
            x[i], x[j] = x[j], x[i]

    def sample(self, population, k, *, counts=None):
        pool = list(population)
        k = int(k)
        if counts is not None:
            pool = [item for item, count in zip(population, counts) for _ in range(int(count))]
        if k > len(pool):
            raise ValueError("sample larger than population or is negative")
        self.shuffle(pool)
        return pool[:k]

    def uniform(self, a, b):
        return a + (b - a) * self.random()

    def triangular(self, low=0.0, high=1.0, mode=None):
        if mode is None:
            mode = (low + high) / 2.0
        c = (mode - low) / (high - low)
        u = self.random()
        if u < c:
            return low + (high - low) * (u * c) ** 0.5
        return high - (high - low) * ((1.0 - u) * (1.0 - c)) ** 0.5


def _bisect(cumulative, value):
    low, high = 0, len(cumulative) - 1
    while low < high:
        mid = (low + high) // 2
        if cumulative[mid] < value:
            low = mid + 1
        else:
            high = mid
    return low


_instance = Random()


def seed(a=None, version=2):
    _instance.seed(a, version)


def random():
    return _instance.random()


def getrandbits(k):
    return _instance.getrandbits(k)


def randbytes(n):
    return _instance.randbytes(n)


def randrange(start, stop=None, step=1):
    return _instance.randrange(start, stop, step)


def randint(a, b):
    return _instance.randint(a, b)


def choice(seq):
    return _instance.choice(seq)


def choices(population, weights=None, *, cum_weights=None, k=1):
    return _instance.choices(population, weights, cum_weights=cum_weights, k=k)


def shuffle(x):
    _instance.shuffle(x)


def sample(population, k, *, counts=None):
    return _instance.sample(population, k, counts=counts)


def uniform(a, b):
    return _instance.uniform(a, b)


def triangular(low=0.0, high=1.0, mode=None):
    return _instance.triangular(low, high, mode)
