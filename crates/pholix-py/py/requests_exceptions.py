class RequestException(Exception):
    pass


class ConnectionError(RequestException):
    pass


class Timeout(RequestException):
    pass


class HTTPError(RequestException):
    pass


class TooManyRedirects(RequestException):
    pass


class InvalidURL(RequestException):
    pass
