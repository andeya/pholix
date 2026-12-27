// Node 内置模块的纯 JS 实现（`node:` 协议）。
//
// 覆盖的 Node 插件与 `node:` 站点 bundle 用到的子集，并且刻意保持同步/简单：
// `path`、`querystring`、`events`、`buffer`、`crypto`、`http`、`https`、`url`、`os`、`process`、
// `fs`、`zlib`、`timers`、`stream`、`assert`、`util`，以及基于宿主 HTTP 的 `axios` 最小垫片。
// `http.createServer` 不监听端口，请求由宿主直接分派到已注册的
// handler（`__pholix_http_dispatch`）；`child_process` 仍不提供。
(() => {
  if (globalThis.__pholix_node) return;

  // QuickJS 没有 V8 的 `Error.captureStackTrace`；依赖它的库（如 avvio/fastify）只需不报错。
  if (typeof Error.captureStackTrace !== "function") {
    Error.captureStackTrace = (target) => {
      if (target && typeof target === "object" && target.stack === undefined) {
        target.stack = new Error().stack;
      }
    };
  }

  const utf8Bytes = (input) => {
    const bytes = [];
    for (const char of String(input)) {
      const code = char.codePointAt(0);
      if (code < 0x80) bytes.push(code);
      else if (code < 0x800) bytes.push(0xc0 | (code >> 6), 0x80 | (code & 63));
      else if (code < 0x10000)
        bytes.push(0xe0 | (code >> 12), 0x80 | ((code >> 6) & 63), 0x80 | (code & 63));
      else
        bytes.push(
          0xf0 | (code >> 18),
          0x80 | ((code >> 12) & 63),
          0x80 | ((code >> 6) & 63),
          0x80 | (code & 63),
        );
    }
    return Uint8Array.from(bytes);
  };

  const utf8String = (bytes) => {
    let text = "";
    for (let index = 0; index < bytes.length; ) {
      const byte = bytes[index++];
      let code;
      if (byte < 0x80) code = byte;
      else if (byte < 0xe0) code = ((byte & 0x1f) << 6) | (bytes[index++] & 0x3f);
      else if (byte < 0xf0)
        code = ((byte & 0x0f) << 12) | ((bytes[index++] & 0x3f) << 6) | (bytes[index++] & 0x3f);
      else
        code =
          ((byte & 0x07) << 18) |
          ((bytes[index++] & 0x3f) << 12) |
          ((bytes[index++] & 0x3f) << 6) |
          (bytes[index++] & 0x3f);
      text += String.fromCodePoint(code);
    }
    return text;
  };

  const BASE64 = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

  const base64Encode = (bytes) => {
    let text = "";
    for (let index = 0; index < bytes.length; index += 3) {
      const a = bytes[index];
      const b = index + 1 < bytes.length ? bytes[index + 1] : 0;
      const c = index + 2 < bytes.length ? bytes[index + 2] : 0;
      text += BASE64[a >> 2];
      text += BASE64[((a & 3) << 4) | (b >> 4)];
      text += index + 1 < bytes.length ? BASE64[((b & 15) << 2) | (c >> 6)] : "=";
      text += index + 2 < bytes.length ? BASE64[c & 63] : "=";
    }
    return text;
  };

  const base64Decode = (input) => {
    const text = String(input).replace(/[\s=]/g, "");
    const bytes = [];
    let buffer = 0;
    let bits = 0;
    for (const char of text) {
      const value = BASE64.indexOf(char);
      if (value < 0) throw new Error("Invalid base64");
      buffer = (buffer << 6) | value;
      bits += 6;
      if (bits >= 8) {
        bits -= 8;
        bytes.push((buffer >> bits) & 255);
      }
    }
    return Uint8Array.from(bytes);
  };

  const hexEncode = (bytes) =>
    Array.from(bytes, (byte) => byte.toString(16).padStart(2, "0")).join("");

  const hexDecode = (input) => {
    const text = String(input);
    if (text.length % 2 !== 0) throw new Error("Invalid hex");
    const bytes = new Uint8Array(text.length / 2);
    for (let index = 0; index < bytes.length; index += 1) {
      const value = Number.parseInt(text.slice(index * 2, index * 2 + 2), 16);
      if (Number.isNaN(value)) throw new Error("Invalid hex");
      bytes[index] = value;
    }
    return bytes;
  };

  class Buffer extends Uint8Array {
    static from(value, encoding) {
      if (value instanceof Uint8Array) return new Buffer(value);
      if (value instanceof ArrayBuffer) return new Buffer(new Uint8Array(value));
      if (Array.isArray(value)) return new Buffer(Uint8Array.from(value));
      const text = String(value ?? "");
      const label = String(encoding ?? "utf8").toLowerCase();
      if (label === "base64") return new Buffer(base64Decode(text));
      if (label === "hex") return new Buffer(hexDecode(text));
      if (label === "latin1" || label === "binary") return new Buffer(Uint8Array.from(text, (c) => c.charCodeAt(0) & 255));
      return new Buffer(utf8Bytes(text));
    }

    static alloc(size, fill) {
      const bytes = new Buffer(new Uint8Array(Math.max(0, Number(size) || 0)));
      if (fill !== undefined && bytes.length > 0) bytes.fill(typeof fill === "number" ? fill : Number(fill) || 0);
      return bytes;
    }

    static allocUnsafe(size) {
      return Buffer.alloc(size);
    }

    static allocUnsafeSlow(size) {
      return Buffer.alloc(size);
    }

    static isEncoding(encoding) {
      return /^(utf-?8|ascii|latin1|binary|base64|hex|ucs-?2|utf-?16le)$/i.test(String(encoding));
    }

    static compare(left, right) {
      const a = Buffer.from(left);
      const b = Buffer.from(right);
      const length = Math.min(a.length, b.length);
      for (let index = 0; index < length; index += 1) {
        if (a[index] !== b[index]) return a[index] < b[index] ? -1 : 1;
      }
      return a.length === b.length ? 0 : a.length < b.length ? -1 : 1;
    }

    static concat(items) {
      const list = Array.from(items, (item) => Buffer.from(item));
      const total = list.reduce((sum, item) => sum + item.length, 0);
      const bytes = Buffer.alloc(total);
      let offset = 0;
      for (const item of list) {
        bytes.set(item, offset);
        offset += item.length;
      }
      return bytes;
    }

    static byteLength(value, encoding) {
      return Buffer.from(value, encoding).length;
    }

    static isBuffer(value) {
      return value instanceof Buffer;
    }

    toString(encoding, start, end) {
      const bytes = this.subarray(start ?? 0, end ?? this.length);
      const label = String(encoding ?? "utf8").toLowerCase();
      if (label === "base64") return base64Encode(bytes);
      if (label === "hex") return hexEncode(bytes);
      if (label === "latin1" || label === "binary") return String.fromCharCode(...bytes);
      return utf8String(bytes);
    }

    slice(start, end) {
      return new Buffer(this.subarray(start, end));
    }

    equals(other) {
      const bytes = Buffer.from(other);
      if (bytes.length !== this.length) return false;
      for (let index = 0; index < this.length; index += 1) if (this[index] !== bytes[index]) return false;
      return true;
    }

    toJSON() {
      return { type: "Buffer", data: Array.from(this) };
    }
  }

  const normalizeSegments = (parts) => {
    const stack = [];
    for (const part of parts) {
      if (!part || part === ".") continue;
      if (part === "..") {
        if (stack.length > 0 && stack[stack.length - 1] !== "..") stack.pop();
        else if (!parts.absolute) stack.push("..");
      } else {
        stack.push(part);
      }
    }
    return stack;
  };

  const split = (text) => {
    const value = String(text ?? "");
    const absolute = value.startsWith("/");
    const parts = value.split("/");
    parts.absolute = absolute;
    return parts;
  };

  const path = {
    sep: "/",
    delimiter: ":",
    posix: null,
    win32: null,
    normalize(value) {
      const parts = split(value);
      const stack = normalizeSegments(parts);
      const joined = stack.join("/");
      if (parts.absolute) return "/" + joined;
      return joined || ".";
    },
    join(...items) {
      const parts = items.filter((item) => item !== undefined && item !== null && item !== "").map(String);
      if (parts.length === 0) return ".";
      const absolute = parts[0].startsWith("/");
      const stack = normalizeSegments(parts.flatMap((part) => part.split("/")));
      const joined = stack.join("/");
      if (absolute) return "/" + joined;
      return joined || ".";
    },
    resolve(...items) {
      let resolved = "";
      for (let index = items.length - 1; index >= 0; index -= 1) {
        const part = String(items[index] ?? "");
        if (!part) continue;
        resolved = resolved ? part + "/" + resolved : part;
        if (part.startsWith("/")) break;
      }
      if (!resolved) return "/";
      if (!resolved.startsWith("/")) resolved = "/" + resolved;
      return path.normalize(resolved);
    },
    isAbsolute(value) {
      return String(value ?? "").startsWith("/");
    },
    basename(value, suffix) {
      const text = path.normalize(value);
      const name = text === "/" ? "" : text.slice(text.lastIndexOf("/") + 1);
      if (suffix && name.endsWith(suffix) && name !== suffix) return name.slice(0, -suffix.length);
      return name;
    },
    dirname(value) {
      const text = path.normalize(value);
      const index = text.lastIndexOf("/");
      if (index < 0) return ".";
      if (index === 0) return "/";
      return text.slice(0, index);
    },
    extname(value) {
      const name = path.basename(value);
      const index = name.lastIndexOf(".");
      return index <= 0 ? "" : name.slice(index);
    },
    parse(value) {
      const text = path.normalize(value);
      const base = path.basename(text);
      const ext = path.extname(text);
      return {
        root: text.startsWith("/") ? "/" : "",
        dir: text === base ? "." : path.dirname(text),
        base,
        ext,
        name: ext ? base.slice(0, -ext.length) : base,
      };
    },
    format(parsed) {
      const dir = parsed.dir ?? parsed.root ?? "";
      const base = parsed.base ?? (parsed.name ?? "") + (parsed.ext ?? "");
      return path.join(dir, base);
    },
  };
  path.posix = path;
  path.win32 = path;

  const querystring = {
    parse(text) {
      const result = Object.create(null);
      const value = String(text ?? "").replace(/^\?/, "");
      if (!value) return result;
      for (const pair of value.split("&")) {
        if (!pair) continue;
        const index = pair.indexOf("=");
        const key = decodeURIComponent((index < 0 ? pair : pair.slice(0, index)).replace(/\+/g, " "));
        const item = index < 0 ? "" : decodeURIComponent(pair.slice(index + 1).replace(/\+/g, " "));
        if (result[key] === undefined) result[key] = item;
        else if (Array.isArray(result[key])) result[key].push(item);
        else result[key] = [result[key], item];
      }
      return result;
    },
    stringify(values) {
      const pairs = [];
      for (const [key, raw] of Object.entries(values ?? {})) {
        const list = Array.isArray(raw) ? raw : [raw];
        for (const item of list) {
          if (item === undefined) continue;
          pairs.push(encodeURIComponent(key) + "=" + encodeURIComponent(item === null ? "" : item));
        }
      }
      return pairs.join("&");
    },
    encode: (value) => encodeURIComponent(value),
    decode: (value) => decodeURIComponent(value),
    escape: (value) => encodeURIComponent(value),
    unescape: (value) => decodeURIComponent(value),
  };

  // Node 的 EventEmitter 允许 `Object.create(EventEmitter.prototype)` 这类不跑构造器的用法，
  // 所以事件表按需创建，而不是假设构造函数已经执行。
  const eventMap = (target) => {
    if (!(target.__events instanceof Map)) target.__events = new Map();
    return target.__events;
  };

  class EventEmitter {
    constructor() {
      this.__events = new Map();
      this.__maxListeners = 10;
    }

    on(name, listener) {
      const map = eventMap(this);
      const list = map.get(name) ?? [];
      list.push(listener);
      map.set(name, list);
      return this;
    }

    addListener(name, listener) {
      return this.on(name, listener);
    }

    prependListener(name, listener) {
      const map = eventMap(this);
      const list = map.get(name) ?? [];
      list.unshift(listener);
      map.set(name, list);
      return this;
    }

    once(name, listener) {
      const wrapper = (...args) => {
        this.removeListener(name, wrapper);
        return listener(...args);
      };
      wrapper.listener = listener;
      return this.on(name, wrapper);
    }

    prependOnceListener(name, listener) {
      const wrapper = (...args) => {
        this.removeListener(name, wrapper);
        return listener(...args);
      };
      wrapper.listener = listener;
      return this.prependListener(name, wrapper);
    }

    off(name, listener) {
      return this.removeListener(name, listener);
    }

    removeListener(name, listener) {
      const map = eventMap(this);
      const list = map.get(name);
      if (!list) return this;
      const index = list.findIndex((item) => item === listener || item.listener === listener);
      if (index >= 0) list.splice(index, 1);
      if (list.length === 0) map.delete(name);
      return this;
    }

    removeAllListeners(name) {
      const map = eventMap(this);
      if (name === undefined) map.clear();
      else map.delete(name);
      return this;
    }

    listeners(name) {
      return (eventMap(this).get(name) ?? []).map((item) => item.listener ?? item);
    }

    rawListeners(name) {
      return [...(eventMap(this).get(name) ?? [])];
    }

    eventNames() {
      return [...eventMap(this).keys()];
    }

    listenerCount(name) {
      return (eventMap(this).get(name) ?? []).length;
    }

    setMaxListeners(size) {
      this.__maxListeners = Number(size) || 0;
      return this;
    }

    getMaxListeners() {
      return this.__maxListeners ?? 10;
    }

    emit(name, ...args) {
      const list = eventMap(this).get(name);
      if (!list || list.length === 0) return false;
      for (const listener of Array.from(list)) listener.apply(this, args);
      return true;
    }
  }

  const digest = (algorithm, value) => {
    if (typeof value !== "string") throw new Error("node:crypto 只支持文本输入");
    const name = String(algorithm).toLowerCase();
    if (name === "md5") return globalThis.__pholix_host.md5X(value);
    if (name === "sha256") return globalThis.__pholix_host.sha256X(value);
    throw new Error("unsupported hash: " + name);
  };

  const crypto = {
    createHash(algorithm) {
      const chunks = [];
      return {
        update(value) {
          if (typeof value !== "string") throw new Error("node:crypto 只支持文本输入");
          chunks.push(value);
          return this;
        },
        digest(encoding) {
          const hex = digest(algorithm, chunks.join(""));
          const label = String(encoding ?? "hex").toLowerCase();
          if (label === "hex") return hex;
          if (label === "base64") return base64Encode(hexDecode(hex));
          throw new Error("unsupported encoding: " + label);
        },
      };
    },
    randomBytes(size) {
      return Buffer.from(globalThis.__pholix_host.randomX(Number(size) || 0));
    },
  };

  const request = (options, callback) => {
    const value = typeof options === "string" ? { url: options } : options ?? {};
    const emitter = new EventEmitter();
    Promise.resolve()
      .then(() => {
        const result = globalThis.__pholix_host.req(String(value.url ?? value.href ?? ""), {
          headers: value.headers ?? {},
          method: value.method ?? "GET",
          body: value.body ?? value.data ?? "",
        });
        const response = new EventEmitter();
        response.statusCode = result.code;
        response.headers = result.headers ?? {};
        const body = typeof result.content === "string" ? result.content : Buffer.from(result.content ?? "");
        emitter.emit("response", response);
        if (typeof callback === "function") callback(response);
        response.emit("data", body);
        response.emit("end");
        emitter.emit("end");
        return response;
      })
      .catch((error) => emitter.emit("error", error));
    emitter.end = () => {};
    emitter.write = (chunk) => {
      value.body = (value.body ?? "") + String(chunk);
      return true;
    };
    emitter.setHeader = (name, item) => {
      value.headers = Object.assign({}, value.headers ?? {}, { [name]: item });
    };
    return emitter;
  };

  // `node:http` 服务端：内存内注册 handler，不打开任何端口；宿主通过
  // `__pholix_http_dispatch` 把 `/home` 等请求直接交给 handler 并等 `res.end`。
  const createServer = (listener) => {
    const emitter = new EventEmitter();
    return {
      listening: false,
      handler: typeof listener === "function" ? listener : null,
      on(event, callback) {
        if (event === "request" && typeof callback === "function") this.handler = callback;
        else emitter.on(event, callback);
        return this;
      },
      once(event, callback) {
        if (event === "request" && typeof callback === "function") this.handler = callback;
        else emitter.once(event, callback);
        return this;
      },
      addListener(event, callback) {
        return this.on(event, callback);
      },
      prependListener(event, callback) {
        emitter.prependListener(event, callback);
        return this;
      },
      prependOnceListener(event, callback) {
        emitter.prependOnceListener(event, callback);
        return this;
      },
      removeListener(event, callback) {
        emitter.removeListener(event, callback);
        return this;
      },
      off(event, callback) {
        emitter.removeListener(event, callback);
        return this;
      },
      removeAllListeners(event) {
        emitter.removeAllListeners(event);
        return this;
      },
      listeners(event) {
        return emitter.listeners(event);
      },
      listenerCount(event) {
        return emitter.listenerCount(event);
      },
      emit(event, ...args) {
        return emitter.emit(event, ...args);
      },
      listen(...args) {
        const callback = args.find((arg) => typeof arg === "function");
        this.listening = true;
        globalThis.__pholix_http_server = this;
        if (callback) Promise.resolve().then(() => callback());
        emitter.emit("listening");
        return this;
      },
      close(callback) {
        this.listening = false;
        if (globalThis.__pholix_http_server === this) globalThis.__pholix_http_server = null;
        emitter.emit("close");
        if (callback) Promise.resolve().then(() => callback());
        return this;
      },
      address() {
        return { address: "127.0.0.1", family: "IPv4", port: 0 };
      },
    };
  };

  globalThis.__pholix_http_dispatch = (method, url, headersJson, body) =>
    new Promise((resolve, reject) => {
      const server = globalThis.__pholix_http_server;
      if (!server || typeof server.handler !== "function") {
        reject(new Error("node:http server is not listening"));
        return;
      }
      const headers = JSON.parse(headersJson || "{}");
      const req = Object.assign(new EventEmitter(), {
        method: String(method || "GET"),
        url: String(url || "/"),
        headers,
        httpVersion: "1.1",
        socket: { remoteAddress: "127.0.0.1" },
      });
      const chunks = [];
      let ended = false;
      const res = Object.assign(new EventEmitter(), {
        statusCode: 200,
        statusMessage: "OK",
        headersSent: false,
        __headers: {},
        setHeader(name, value) {
          this.__headers[String(name).toLowerCase()] = value;
          return this;
        },
        getHeader(name) {
          return this.__headers[String(name).toLowerCase()];
        },
        getHeaders() {
          return Object.assign({}, this.__headers);
        },
        getHeaderNames() {
          return Object.keys(this.__headers);
        },
        hasHeader(name) {
          return Object.prototype.hasOwnProperty.call(this.__headers, String(name).toLowerCase());
        },
        appendHeader(name, value) {
          const key = String(name).toLowerCase();
          const previous = this.__headers[key];
          this.__headers[key] = previous === undefined ? value : [].concat(previous, value).join(", ");
          return this;
        },
        removeHeader(name) {
          delete this.__headers[String(name).toLowerCase()];
        },
        flushHeaders() {},
        setTimeout() {
          return this;
        },
        writeHead(status, reason, extra) {
          this.statusCode = Number(status) || 200;
          const values = typeof reason === "object" && reason !== null ? reason : extra;
          if (values) for (const [key, value] of Object.entries(values)) this.setHeader(key, value);
          return this;
        },
        write(chunk) {
          if (chunk !== undefined && chunk !== null) chunks.push(Buffer.from(chunk));
          return true;
        },
        end(chunk, encoding, callback) {
          if (typeof chunk === "function") { callback = chunk; chunk = undefined; }
          if (typeof encoding === "function") { callback = encoding; encoding = undefined; }
          if (chunk !== undefined && chunk !== null)
            chunks.push(Buffer.from(chunk, typeof encoding === "string" ? encoding : undefined));
          if (!ended) {
            ended = true;
            this.headersSent = true;
            resolve({ status: this.statusCode, headers: this.__headers, body: utf8String(Buffer.concat(chunks)) });
            this.emit("finish");
          }
          if (typeof callback === "function") callback();
          return this;
        },
        json(value) {
          this.setHeader("content-type", "application/json; charset=utf-8");
          return this.end(JSON.stringify(value));
        },
        send(value) {
          return this.end(typeof value === "string" ? value : JSON.stringify(value));
        },
        status(code) {
          this.statusCode = Number(code) || 200;
          return this;
        },
      });
      const bodyBytes = Buffer.from(String(body ?? ""), "utf8");
      try {
        server.handler(req, res);
        req.emit("data", bodyBytes);
        req.emit("end");
      } catch (error) {
        reject(error);
      }
    });

  const http = {
    request,
    get(options, callback) {
      const emitter = request(options, callback);
      emitter.end();
      return emitter;
    },
    createServer,
    Agent: class Agent {
      constructor(options) {
        this.options = options ?? {};
      }
    },
    STATUS_CODES: { 200: "OK", 301: "Moved Permanently", 302: "Found", 400: "Bad Request", 403: "Forbidden", 404: "Not Found", 500: "Internal Server Error" },
  };

  const url = {
    parse(value) {
      const text = String(value ?? "");
      const match = /^([a-zA-Z][\w+.-]*:)?\/\/([^/?#]*)([^?#]*)(\?[^#]*)?(#.*)?$/.exec(text);
      if (!match) return { href: text, pathname: text, search: "", query: "", hash: "" };
      const query = (match[4] ?? "").replace(/^\?/, "");
      return {
        href: text,
        protocol: match[1] ?? "",
        host: match[2] ?? "",
        hostname: (match[2] ?? "").split(":")[0],
        port: (match[2] ?? "").split(":")[1] ?? "",
        pathname: match[3] ?? "",
        search: match[4] ?? "",
        query,
        hash: match[5] ?? "",
      };
    },
    format(parsed) {
      const protocol = parsed.protocol ?? "";
      const host = parsed.host ?? parsed.hostname ?? "";
      return protocol + "//" + host + (parsed.pathname ?? "") + (parsed.search ?? "") + (parsed.hash ?? "");
    },
    resolve(parent, child) {
      const target = String(child ?? "");
      if (/^[a-zA-Z][\w+.-]*:\/\//.test(target)) return target;
      const base = url.parse(parent);
      if (target.startsWith("/")) return `${base.protocol}//${base.host}${target}`;
      const directory = (base.pathname ?? "/").replace(/[^/]*$/, "");
      return `${base.protocol}//${base.host}${path.normalize(directory + target)}`;
    },
    URLSearchParams: class URLSearchParams {
      constructor(init) {
        this.__pairs = [];
        if (typeof init === "string") {
          const parsed = querystring.parse(init);
          for (const [key, value] of Object.entries(parsed)) {
            for (const item of Array.isArray(value) ? value : [value]) this.__pairs.push([key, item]);
          }
        } else if (init) {
          for (const [key, value] of Object.entries(init)) this.__pairs.push([key, String(value)]);
        }
      }

      get(name) {
        const pair = this.__pairs.find(([key]) => key === name);
        return pair ? pair[1] : null;
      }

      set(name, value) {
        this.delete(name);
        this.__pairs.push([name, String(value)]);
      }

      append(name, value) {
        this.__pairs.push([name, String(value)]);
      }

      delete(name) {
        this.__pairs = this.__pairs.filter(([key]) => key !== name);
      }

      getAll(name) {
        return this.__pairs.filter(([key]) => key === name).map(([, value]) => value);
      }

      has(name) {
        return this.__pairs.some(([key]) => key === name);
      }

      toString() {
        return this.__pairs
          .map(([key, value]) => encodeURIComponent(key) + "=" + encodeURIComponent(value))
          .join("&");
      }

      [Symbol.iterator]() {
        return this.__pairs[Symbol.iterator]();
      }
    },
  };
  url.pathToFileURL = (input) => {
    const text = String(input ?? "");
    const normalized = text.replace(/\\/g, "/");
    const href = "file://" + (normalized.startsWith("/") ? "" : "/") + encodeURI(normalized);
    return new url.URL(href);
  };
  url.fileURLToPath = (input) => {
    const text = typeof input === "string" ? input : input && input.href ? String(input.href) : String(input);
    return decodeURIComponent(text.replace(/^file:\/\//, ""));
  };
  url.URL = class URL {
    constructor(input, base) {
      const parsed = url.parse(base ? url.resolve(base, input) : input);
      this.href = parsed.href;
      this.protocol = parsed.protocol;
      this.host = parsed.host;
      this.hostname = parsed.hostname;
      this.pathname = parsed.pathname;
      this.search = parsed.search;
      this.hash = parsed.hash;
      this.searchParams = new url.URLSearchParams(parsed.query);
    }

    toString() {
      return this.href;
    }
  };

  const stdStream = (label) => {
    const stream = new EventEmitter();
    stream.isTTY = false;
    stream.columns = 80;
    stream.write = (chunk) => {
      const text = typeof chunk === "string" ? chunk : utf8String(chunk);
      if (label === "stdout" && text.trim()) console.log(text.replace(/\n$/, ""));
      return true;
    };
    stream.end = () => stream;
    stream.on = EventEmitter.prototype.on.bind(stream);
    return stream;
  };

  const process = {
    env: {},
    argv: [],
    platform: "linux",
    arch: "x64",
    pid: 1,
    version: "v18.0.0-pholix",
    versions: { node: "18.0.0-pholix" },
    stdout: stdStream("stdout"),
    stderr: stdStream("stderr"),
    nextTick: (callback, ...args) => Promise.resolve().then(() => callback(...args)),
    cwd: () => "/",
    umask: () => 0,
    emitWarning: (warning) => console.log("Warning: " + (warning && warning.message ? warning.message : warning)),
    hrtime: Object.assign((previous) => {
      const now = Date.now() * 1e6;
      const value = [Math.floor(now / 1e9), Math.floor(now % 1e9)];
      if (!previous) return value;
      return [value[0] - previous[0], value[1] - previous[1]];
    }, { bigint: () => BigInt(Date.now()) * 1000000n }),
    memoryUsage: () => ({ rss: 0, heapTotal: 0, heapUsed: 0, external: 0 }),
    on: () => process,
    once: () => process,
    off: () => process,
    removeListener: () => process,
    emit: () => false,
  };

  const tty = {
    isatty: () => false,
    ReadStream: class ReadStream {},
    WriteStream: class WriteStream {},
  };

  // 内存 http 服务不真监听端口，`dns.lookup` 只需把主机名原样交回回调。
  const dnsLookup = (hostname, options, callback) => {
    let settings = options;
    let done = callback;
    if (typeof settings === "function") {
      done = settings;
      settings = {};
    }
    const host = String(hostname || "localhost");
    const address = /^\d+(\.\d+){3}$/.test(host) || host === "localhost" ? host : host;
    Promise.resolve().then(() => {
      if (typeof done !== "function") return;
      if (settings && settings.all) done(null, [{ address, family: 4 }]);
      else done(null, address, 4);
    });
  };
  // 单线程宿主：`worker_threads` 只提供主线程标识，`Worker` 明确不可用。
  const workerThreads = {
    isMainThread: true,
    workerData: null,
    parentPort: null,
    threadId: 0,
    Worker: class Worker {
      constructor() {
        throw new Error("worker_threads 在 pholix 中不可用");
      }
    },
    MessageChannel: class MessageChannel {
      constructor() {
        this.port1 = { postMessage() {}, on() {}, close() {} };
        this.port2 = { postMessage() {}, on() {}, close() {} };
      }
    },
    MessagePort: class MessagePort {},
  };

  class AsyncResource {
    constructor(type, options) {
      this.type = String(type ?? "");
      this.options = options ?? {};
    }

    runInAsyncScope(callback, thisArg, ...args) {
      return callback.apply(thisArg, args);
    }

    bind(callback) {
      const self = this;
      return function bound(...args) {
        return self.runInAsyncScope(callback, this, ...args);
      };
    }

    emitDestroy() {
      return this;
    }

    asyncId() {
      return 0;
    }

    triggerAsyncId() {
      return 0;
    }
  }

  const asyncHooks = {
    AsyncResource,
    AsyncLocalStorage: class AsyncLocalStorage {
      constructor() {
        this.store = undefined;
      }

      getStore() {
        return this.store;
      }

      run(store, callback, ...args) {
        const previous = this.store;
        this.store = store;
        try {
          return callback(...args);
        } finally {
          this.store = previous;
        }
      }

      enterWith(store) {
        this.store = store;
      }

      exit(callback, ...args) {
        const previous = this.store;
        this.store = undefined;
        try {
          return callback(...args);
        } finally {
          this.store = previous;
        }
      }

      disable() {}
    },
    executionAsyncId: () => 0,
    triggerAsyncId: () => 0,
    createHook: () => ({
      enable() {
        return this;
      },
      disable() {
        return this;
      },
    }),
  };

  // `module`：只提供 `createRequire`（转发到 bundle 的全局 require）与最小 `Module`。
  const nodeModule = {
    builtinModules: [
      "path",
      "querystring",
      "events",
      "fs",
      "zlib",
      "buffer",
      "crypto",
      "http",
      "https",
      "timers",
      "url",
      "os",
      "process",
      "stream",
      "assert",
      "util",
      "tty",
      "dns",
      "module",
      "worker_threads",
    ],
    createRequire(filename) {
      const base = filename ? String(filename) : "";
      return (specifier) => {
        const key = String(specifier);
        if ((key.startsWith(".") || key.startsWith("/")) && base) {
          const resolved = new URL(key, /^[a-z][a-z0-9+.-]*:\/\//i.test(base) ? base : "file://" + base).href;
          return globalThis.require(resolved);
        }
        return globalThis.require(key);
      };
    },
    Module: class Module {
      constructor(id) {
        this.id = id;
        this.exports = {};
      }
    },
    _cache: {},
    _extensions: {},
  };

  // 宿主 HTTP 走 pholix-net，不暴露原始 TCP/TLS 套接字；模块存在但建连明确报错。
  const net = {
    isIP: (value) => {
      const text = String(value ?? "");
      if (/^\d{1,3}(\.\d{1,3}){3}$/.test(text)) return 4;
      if (text.includes(":")) return 6;
      return 0;
    },
    isIPv4: (value) => net.isIP(value) === 4,
    isIPv6: (value) => net.isIP(value) === 6,
    connect() {
      throw new Error("net.connect 在 pholix 中不可用");
    },
    createConnection() {
      throw new Error("net.createConnection 在 pholix 中不可用");
    },
    createServer() {
      throw new Error("net.createServer 在 pholix 中不可用");
    },
    Socket: class Socket extends EventEmitter {},
    Server: class Server extends EventEmitter {},
    BlockList: class BlockList {},
    SocketAddress: class SocketAddress {
      constructor(options) {
        Object.assign(this, options || {});
      }
    },
  };
  const tls = {
    connect() {
      throw new Error("tls.connect 在 pholix 中不可用");
    },
    createServer() {
      throw new Error("tls.createServer 在 pholix 中不可用");
    },
    createSecureContext: (options) => options || {},
    TLSSocket: class TLSSocket extends EventEmitter {},
    DEFAULT_MIN_VERSION: "TLSv1.2",
    DEFAULT_MAX_VERSION: "TLSv1.3",
    rootCertificates: [],
  };

  const dns = {
    lookup: dnsLookup,
    promises: {
      lookup: (hostname) => Promise.resolve({ address: String(hostname || "localhost"), family: 4 }),
    },
    Resolver: class Resolver {
      resolve(hostname, callback) {
        if (typeof callback === "function") Promise.resolve().then(() => callback(null, [String(hostname)]));
      }
    },
  };

  const os = {
    EOL: "\n",
    platform: () => "linux",
    arch: () => "x64",
    type: () => "Linux",
    tmpdir: () => "/tmp",
    homedir: () => "/",
    cpus: () => [],
    hostname: () => "pholix",
    release: () => "",
  };

  const fsCall = (operation, payload) => {
    if (typeof __pholix_fs !== "function") throw new Error("fs is unavailable in this host");
    const result = JSON.parse(__pholix_fs(operation, JSON.stringify(payload)));
    if (result.error) throw new Error(result.error);
    return result;
  };

  // `fs`：根为应用数据目录，路径越界或未绑定数据目录时抛错。
  const fsEncode = (data) => base64Encode(Buffer.from(data == null ? "" : data));
  const fs = {
    readFileSync: (path, options) => {
      const bytes = Buffer.from(base64Decode(fsCall("read", { path: String(path) }).data));
      const encoding = typeof options === "string" ? options : options && options.encoding;
      return encoding ? bytes.toString(encoding) : bytes;
    },
    writeFileSync: (path, data, options) => {
      const encoding = typeof options === "string" ? options : options && options.encoding;
      const text = bufferLike(data) && encoding ? null : String(data);
      const body = text === null ? data : Buffer.from(text, encoding || "utf8");
      fsCall("write", { path: String(path), data: fsEncode(body) });
    },
    appendFileSync: (path, data, options) => {
      const encoding = typeof options === "string" ? options : options && options.encoding;
      const text = bufferLike(data) && encoding ? null : String(data);
      const body = text === null ? data : Buffer.from(text, encoding || "utf8");
      fsCall("append", { path: String(path), data: fsEncode(body) });
    },
    mkdirSync: (path) => {
      fsCall("mkdir", { path: String(path) });
    },
    unlinkSync: (path) => {
      fsCall("remove", { path: String(path) });
    },
    existsSync: (path) => fsCall("exists", { path: String(path) }).exists,
    readdirSync: (path) => fsCall("list", { path: String(path) }).names,
    statSync: (path) => {
      const result = fsCall("stat", { path: String(path) });
      return { isFile: () => result.file, isDirectory: () => result.dir, size: result.size };
    },
    // 只支持控制台 fd（1/2）：pino/sonic-boom 等日志库直接向 fd 写。
    writeSync: (fd, data) => {
      const bytes = Buffer.from(data);
      if (fd === 1 || fd === 2) console.log(bytes.toString().replace(/\n$/, ""));
      return bytes.length;
    },
    write: (fd, data, ...rest) => {
      const done = rest.find((item) => typeof item === "function");
      try {
        const written = fs.writeSync(fd, data);
        if (done) Promise.resolve().then(() => done(null, written));
      } catch (error) {
        if (done) Promise.resolve().then(() => done(error));
      }
    },
    promises: {},
  };
  const bufferLike = (value) =>
    value != null && typeof value !== "string" && typeof value !== "number";
  fs.promises.writeFile = (path, data, options) =>
    Promise.resolve(fs.writeFileSync(path, data, options));
  fs.promises.appendFile = (path, data, options) =>
    Promise.resolve(fs.appendFileSync(path, data, options));
  fs.promises.mkdir = (path) => Promise.resolve(fs.mkdirSync(path));
  fs.promises.unlink = (path) => Promise.resolve(fs.unlinkSync(path));
  fs.promises.readFile = (path, options) => Promise.resolve(fs.readFileSync(path, options));
  fs.promises.stat = (path) => Promise.resolve(fs.statSync(path));
  fs.promises.readdir = (path) => Promise.resolve(fs.readdirSync(path));
  fs.promises.access = (path) =>
    fs.existsSync(path) ? Promise.resolve() : Promise.reject(new Error("ENOENT: " + String(path)));
  fs.promises.rm = (path) => Promise.resolve(fs.unlinkSync(path));
  fs.promises.rmdir = (path) => Promise.resolve(fs.unlinkSync(path));
  fs.promises.exists = (path) => Promise.resolve(fs.existsSync(path));
  fs.constants = { F_OK: 0, R_OK: 4, W_OK: 2, X_OK: 1 };

  const zlibCall = (operation, input) => {
    if (typeof __pholix_zlib !== "function") throw new Error("zlib is unavailable in this host");
    const result = JSON.parse(__pholix_zlib(operation, base64Encode(Buffer.from(input))));
    if (result.error) throw new Error(result.error);
    return Buffer.from(base64Decode(result.data));
  };

  const zlib = {
    gzipSync: (input) => zlibCall("gzip", input),
    gunzipSync: (input) => zlibCall("gunzip", input),
    deflateSync: (input) => zlibCall("deflate", input),
    inflateSync: (input) => zlibCall("inflate", input),
    constants: {
      Z_NO_FLUSH: 0,
      Z_PARTIAL_FLUSH: 1,
      Z_SYNC_FLUSH: 2,
      Z_FULL_FLUSH: 3,
      Z_FINISH: 4,
      Z_BLOCK: 5,
      Z_OK: 0,
      Z_STREAM_END: 1,
      Z_NEED_DICT: 2,
      Z_ERRNO: -1,
      Z_STREAM_ERROR: -2,
      Z_DATA_ERROR: -3,
      Z_MEM_ERROR: -4,
      Z_BUF_ERROR: -5,
      Z_VERSION_ERROR: -6,
      Z_NO_COMPRESSION: 0,
      Z_BEST_SPEED: 1,
      Z_BEST_COMPRESSION: 9,
      Z_DEFAULT_COMPRESSION: -1,
      Z_FILTERED: 1,
      Z_HUFFMAN_ONLY: 2,
      Z_RLE: 3,
      Z_FIXED: 4,
      Z_DEFAULT_STRATEGY: 0,
      Z_DEFAULT_WINDOWBITS: 15,
      Z_MIN_WINDOWBITS: 8,
      Z_MAX_WINDOWBITS: 15,
      Z_DEFAULT_CHUNK: 16384,
      Z_DEFAULT_MEMLEVEL: 8,
      Z_MAX_MEMLEVEL: 9,
      Z_DEFAULT_LEVEL: 6,
      Z_MIN_LEVEL: -1,
      Z_MAX_LEVEL: 9,
    },
  };
  // Node 的异步形式在本同步运行时等价于「立即完成」：先算结果再回调一次。
  for (const [name, sync] of [
    ["gzip", "gzipSync"],
    ["gunzip", "gunzipSync"],
    ["deflate", "deflateSync"],
    ["inflate", "inflateSync"],
  ]) {
    zlib[name] = (input, options, callback) => {
      const done = typeof options === "function" ? options : callback;
      try {
        const out = zlib[sync](input);
        if (done) done(null, out);
        return undefined;
      } catch (error) {
        if (done) { done(error); return undefined; }
        throw error;
      }
    };
  }

  // 定时器：按到期时间排队，由宿主在等待 Promise 时调用 `__pholix_timers_fire()` 触发；
  // 这样 `setTimeout(fn, 10000)` 之类的超时护栏不会在微任务里立刻误触发（fastify 等框架依赖）。
  const timerState = { next: 0, pending: new Map() };
  const makeTimer = (callback, delay, args, repeat) => {
    const id = ++timerState.next;
    const wait = Math.max(0, Number(delay) || 0);
    const timer = {
      id,
      due: Date.now() + wait,
      callback,
      args,
      interval: repeat ? Math.max(1, wait) : 0,
      unref() {
        return timer;
      },
      ref() {
        return timer;
      },
      hasRef() {
        return false;
      },
      refresh() {
        timer.due = Date.now() + wait;
        timerState.pending.set(id, timer);
        return timer;
      },
      close() {
        timerState.pending.delete(id);
        return timer;
      },
      [Symbol.toPrimitive]() {
        return id;
      },
    };
    timerState.pending.set(id, timer);
    return timer;
  };
  const cancelTimer = (handle) => {
    if (handle === undefined || handle === null) return;
    const id = typeof handle === "object" ? handle.id : Number(handle);
    timerState.pending.delete(id);
  };
  const fireTimers = () => {
    const now = Date.now();
    const due = [];
    for (const timer of timerState.pending.values()) {
      if (timer.due <= now) due.push(timer);
    }
    due.sort((left, right) => left.due - right.due || left.id - right.id);
    let fired = 0;
    for (const timer of due) {
      if (!timerState.pending.has(timer.id)) continue;
      if (timer.interval > 0) timer.due = Date.now() + timer.interval;
      else timerState.pending.delete(timer.id);
      fired += 1;
      if (typeof timer.callback === "function") {
        try {
          timer.callback(...timer.args);
        } catch (error) {
          console.log("timer error: " + (error && error.stack ? error.stack : String(error)));
        }
      }
    }
    return fired;
  };
  globalThis.__pholix_timers_fire = fireTimers;
  const timers = {
    setTimeout: (callback, delay, ...args) => makeTimer(callback, delay, args, false),
    setInterval: (callback, delay, ...args) => makeTimer(callback, delay, args, true),
    setImmediate: (callback, ...args) => makeTimer(callback, 0, args, false),
    clearTimeout: cancelTimer,
    clearInterval: cancelTimer,
    clearImmediate: cancelTimer,
  };

  // `stream`：同步流的最小实现（Readable/Writable/PassThrough），够管道与 `Readable.from` 用。
  class Stream extends EventEmitter {}
  class Readable extends Stream {
    constructor() {
      super();
      this._ended = false;
      this._pending = [];
    }
    push(chunk) {
      if (chunk === null || chunk === undefined) {
        this._ended = true;
        this.emit("end");
        return false;
      }
      const bytes = Buffer.from(chunk);
      const listeners = eventMap(this).get("data") ?? [];
      if (listeners.length === 0) this._pending.push(bytes);
      else this.emit("data", bytes);
      return true;
    }
    on(name, listener) {
      super.on(name, listener);
      if (name === "data") {
        for (const chunk of this._pending.splice(0)) listener(chunk);
        if (this._ended) Promise.resolve().then(() => listener === listener && this.emit("end"));
      }
      return this;
    }
    pipe(dest) {
      this.on("data", (chunk) => dest.write(chunk));
      this.on("end", () => dest.end());
      return dest;
    }
    static from(items) {
      const readable = new Readable();
      Promise.resolve().then(() => {
        if (items != null && typeof items !== "string") {
          for (const item of items) readable.push(item);
        }
        readable.push(null);
      });
      return readable;
    }
  }
  class Writable extends Stream {
    constructor(options) {
      super();
      this._write = options && typeof options.write === "function" ? options.write : null;
    }
    write(chunk, encoding, callback) {
      const done = typeof encoding === "function" ? encoding : callback;
      const bytes = Buffer.from(chunk);
      if (this._write) this._write(bytes, "buffer", done || (() => {}));
      else this.emit("data", bytes);
      if (typeof done === "function" && !this._write) done();
      return true;
    }
    end(chunk, encoding, callback) {
      const done = typeof chunk === "function" ? chunk : typeof encoding === "function" ? encoding : callback;
      if (chunk !== undefined && chunk !== null && typeof chunk !== "function") this.write(chunk);
      this.emit("finish");
      if (typeof done === "function") done();
      return this;
    }
  }
  class PassThrough extends Stream {
    constructor() {
      super();
      this._ended = false;
    }
    write(chunk) {
      this.emit("data", Buffer.from(chunk));
      return true;
    }
    end(chunk) {
      if (chunk !== undefined && chunk !== null) this.write(chunk);
      if (!this._ended) {
        this._ended = true;
        this.emit("end");
        this.emit("finish");
      }
      return this;
    }
    pipe(dest) {
      this.on("data", (chunk) => dest.write(chunk));
      this.on("end", () => dest.end());
      return dest;
    }
  }
  class Duplex extends Stream {
    constructor(options) {
      super();
      this._readable = new Readable();
      this._writable = new Writable(options);
      this._readable.on("data", (chunk) => this.emit("data", chunk));
      this._readable.on("end", () => this.emit("end"));
      this._writable.on("finish", () => this.emit("finish"));
    }

    push(chunk) {
      return this._readable.push(chunk);
    }

    pipe(dest) {
      this._readable.pipe(dest);
      return dest;
    }

    write(chunk, encoding, callback) {
      return this._writable.write(chunk, encoding, callback);
    }

    end(chunk, encoding, callback) {
      return this._writable.end(chunk, encoding, callback);
    }
  }
  class Transform extends Duplex {
    constructor(options) {
      super(options);
      this._transform = options && typeof options.transform === "function" ? options.transform : null;
      this._flush = options && typeof options.flush === "function" ? options.flush : null;
    }

    write(chunk, encoding, callback) {
      const done = typeof encoding === "function" ? encoding : callback;
      if (!this._transform) {
        this.push(chunk);
        if (typeof done === "function") done();
        return true;
      }
      this._transform(Buffer.from(chunk), "buffer", (error, data) => {
        if (error) this.emit("error", error);
        else if (data !== undefined && data !== null) this.push(data);
        if (typeof done === "function") done(error);
      });
      return true;
    }

    end(chunk, encoding, callback) {
      const done =
        typeof chunk === "function" ? chunk : typeof encoding === "function" ? encoding : callback;
      if (chunk !== undefined && chunk !== null && typeof chunk !== "function") this.write(chunk);
      const finish = (error, data) => {
        if (error) this.emit("error", error);
        else {
          if (data !== undefined && data !== null) this.push(data);
          this.push(null);
        }
        this.emit("finish");
        if (typeof done === "function") done(error);
      };
      if (this._flush) this._flush(finish);
      else finish();
      return this;
    }
  }
  const pipeline = (...streams) => {
    const callback = typeof streams[streams.length - 1] === "function" ? streams.pop() : null;
    for (let index = 0; index + 1 < streams.length; index += 1) streams[index].pipe(streams[index + 1]);
    if (callback) Promise.resolve().then(() => callback(null));
    return streams[streams.length - 1];
  };
  const stream = { Stream, Readable, Writable, Duplex, Transform, PassThrough, pipeline };

  const assert = (value, message) => {
    if (!value) throw new Error(message ?? "Assertion failed");
  };
  assert.ok = assert;
  assert.equal = (actual, expected, message) => {
    if (actual != expected) throw new Error(message ?? "Expected " + String(actual) + " == " + String(expected));
  };
  assert.notEqual = (actual, expected, message) => {
    if (actual == expected) throw new Error(message ?? "Expected " + String(actual) + " != " + String(expected));
  };
  assert.strictEqual = (actual, expected, message) => {
    if (actual !== expected) throw new Error(message ?? "Expected " + String(actual) + " === " + String(expected));
  };
  assert.notStrictEqual = (actual, expected, message) => {
    if (actual === expected) throw new Error(message ?? "Expected " + String(actual) + " !== " + String(expected));
  };
  assert.deepStrictEqual = (actual, expected, message) => {
    if (JSON.stringify(actual) !== JSON.stringify(expected))
      throw new Error(message ?? "Expected deep equality");
  };
  assert.throws = (callback, _expected, message) => {
    try {
      callback();
    } catch (error) {
      return error;
    }
    throw new Error(message ?? "Expected function to throw");
  };

  const utilFormat = (format, ...args) => {
    if (typeof format !== "string") return [format, ...args].map((item) => utilInspect(item)).join(" ");
    let index = 0;
    const text = format.replace(/%([sdjifoO%])/g, (match, kind) => {
      if (kind === "%") return "%";
      if (index >= args.length) return match;
      const value = args[index++];
      if (kind === "d" || kind === "i") return String(Number(value));
      if (kind === "j") return JSON.stringify(value);
      if (kind === "o" || kind === "O") return utilInspect(value);
      if (kind === "f") return String(Number(value));
      return String(value);
    });
    const rest = args.slice(index).map((item) => utilInspect(item));
    return rest.length === 0 ? text : text + " " + rest.join(" ");
  };
  const utilInspect = (value) => {
    if (typeof value === "string") return value;
    try {
      const text = JSON.stringify(value);
      return text === undefined ? String(value) : text;
    } catch (error) {
      return String(value);
    }
  };
  const utilInherits = (ctor, superCtor) => {
    if (typeof ctor !== "function" || typeof superCtor !== "function")
      throw new TypeError("The constructor to inherit must be a function");
    ctor.super_ = superCtor;
    Object.setPrototypeOf(ctor.prototype, superCtor.prototype);
  };
  const utilDeprecate = (fn, message) => {
    let warned = false;
    return function deprecated(...args) {
      if (!warned) {
        warned = true;
        console.log("DeprecationWarning: " + message);
      }
      return fn.apply(this, args);
    };
  };
  const utilIsDeepStrictEqual = (left, right) => {
    try {
      assert.deepStrictEqual(left, right);
      return true;
    } catch (error) {
      return false;
    }
  };
  const util = {
    format: utilFormat,
    inspect: utilInspect,
    inherits: utilInherits,
    deprecate: utilDeprecate,
    isArray: Array.isArray,
    isDeepStrictEqual: utilIsDeepStrictEqual,
    types: {
      isDate: (value) => value instanceof Date,
      isRegExp: (value) => value instanceof RegExp,
      isNativeError: (value) => value instanceof Error,
      isPromise: (value) => !!value && typeof value.then === "function",
      isUint8Array: (value) => value instanceof Uint8Array,
    },
    promisify: (fn) => (...args) =>
      new Promise((resolve, reject) => {
        fn(...args, (error, value) => (error ? reject(error) : resolve(value)));
      }),
  };
  utilInspect.custom = Symbol.for("nodejs.util.inspect.custom");
  util.inspect.custom = utilInspect.custom;

  class TextEncoder {
    encode(text) {
      return utf8Bytes(String(text));
    }
  }
  class TextDecoder {
    decode(input) {
      if (input === null || input === undefined) return "";
      if (input instanceof ArrayBuffer) return utf8String(new Uint8Array(input));
      if (ArrayBuffer.isView(input)) return utf8String(input);
      return String(input);
    }
  }
  util.TextEncoder = TextEncoder;
  util.TextDecoder = TextDecoder;
  globalThis.TextEncoder = TextEncoder;
  globalThis.TextDecoder = TextDecoder;

  // ---- axios 最小垫片：基于宿主同步 HTTP，支持实例、拦截器、params、超时与 JSON 自动解析 ----
  const axiosMethods = ["get", "post", "put", "patch", "delete", "head", "options"];
  const axiosHeaderMaps = ["common"].concat(axiosMethods);

  const axiosCloneValue = (value) =>
    value && typeof value === "object" && !Array.isArray(value)
      ? Object.assign({}, value)
      : value;

  const axiosMergeHeaders = (left, right) => {
    const out = {};
    const put = (source) => {
      if (!source || typeof source !== "object") return;
      for (const key of Object.keys(source)) {
        const value = source[key];
        if (value === undefined || value === null) continue;
        for (const existing of Object.keys(out)) {
          if (existing.toLowerCase() === key.toLowerCase()) delete out[existing];
        }
        const previous = out[key];
        if (
          previous &&
          typeof previous === "object" &&
          value &&
          typeof value === "object" &&
          !Array.isArray(value)
        ) {
          out[key] = Object.assign({}, previous, value);
        } else {
          out[key] = axiosCloneValue(value);
        }
      }
    };
    put(left);
    put(right);
    return out;
  };

  const axiosFlattenHeaders = (headers, method) => {
    const out = {};
    const put = (source) => {
      if (!source || typeof source !== "object") return;
      for (const key of Object.keys(source)) {
        const value = source[key];
        if (value === undefined || value === null) continue;
        for (const existing of Object.keys(out)) {
          if (existing.toLowerCase() === key.toLowerCase()) delete out[existing];
        }
        out[key] = value;
      }
    };
    if (!headers || typeof headers !== "object") return out;
    put(headers.common);
    put(headers[method]);
    for (const key of Object.keys(headers)) {
      if (axiosHeaderMaps.includes(key.toLowerCase())) continue;
      put({ [key]: headers[key] });
    }
    return out;
  };

  const axiosHasHeader = (headers, name) =>
    Object.keys(headers).some((key) => key.toLowerCase() === name);

  const axiosEncodeParams = (params) => {
    if (!params) return "";
    if (typeof params === "string") return params.replace(/^\?/, "");
    const SearchParams = globalThis.URLSearchParams;
    if (SearchParams && params instanceof SearchParams) return params.toString();
    const parts = [];
    for (const key of Object.keys(params)) {
      const value = params[key];
      if (value === undefined || value === null) continue;
      const items = Array.isArray(value) ? value : [value];
      for (const item of items) {
        if (item === undefined || item === null) continue;
        const text = typeof item === "object" ? JSON.stringify(item) : String(item);
        parts.push(encodeURIComponent(key) + "=" + encodeURIComponent(text));
      }
    }
    return parts.join("&");
  };

  const axiosSerialize = (data, headers) => {
    if (data === undefined || data === null) return "";
    if (typeof data === "string") return data;
    if (data instanceof ArrayBuffer) return utf8String(new Uint8Array(data));
    if (ArrayBuffer.isView(data)) return utf8String(data);
    const SearchParams = globalThis.URLSearchParams;
    if (SearchParams && data instanceof SearchParams) {
      if (!axiosHasHeader(headers, "content-type"))
        headers["Content-Type"] = "application/x-www-form-urlencoded;charset=utf-8";
      return data.toString();
    }
    if (typeof data === "object") {
      if (!axiosHasHeader(headers, "content-type"))
        headers["Content-Type"] = "application/json;charset=utf-8";
      return JSON.stringify(data);
    }
    return String(data);
  };

  const axiosText = (content) => {
    if (typeof content === "string") return content;
    if (content instanceof ArrayBuffer) return utf8String(new Uint8Array(content));
    if (ArrayBuffer.isView(content)) return utf8String(content);
    return content == null ? "" : String(content);
  };

  const axiosParse = (content, config) => {
    const type = String(config.responseType || "json").toLowerCase();
    if (type === "arraybuffer") {
      if (content instanceof ArrayBuffer) return content;
      if (ArrayBuffer.isView(content))
        return content.buffer.slice(content.byteOffset, content.byteOffset + content.byteLength);
      return utf8Bytes(axiosText(content)).buffer;
    }
    const text = axiosText(content);
    if (type !== "json" || text === "") return text;
    try {
      return JSON.parse(text);
    } catch (error) {
      return text;
    }
  };

  const axiosDefaults = () => ({
    headers: {
      common: {},
      get: {},
      post: {},
      put: {},
      patch: {},
      delete: {},
      head: {},
      options: {},
    },
    timeout: 0,
    baseURL: "",
    responseType: "json",
    validateStatus: (status) => status >= 200 && status < 300,
  });

  const axiosMergeConfig = (base, extra) => {
    const left = base || {};
    const right = extra || {};
    const method = String(right.method || left.method || "get").toLowerCase();
    return Object.assign({}, left, right, {
      method,
      headers: axiosMergeHeaders(left.headers, right.headers),
    });
  };

  const axiosInterceptors = () => ({ request: [], response: [] });

  const axiosManager = (list) => ({
    use(fulfilled, rejected) {
      list.push({ fulfilled, rejected });
      return list.length - 1;
    },
    eject(id) {
      list[id] = null;
    },
    clear() {
      list.length = 0;
    },
  });

  const axiosRun = (list, seed) => {
    let promise = Promise.resolve(seed);
    for (const item of list || []) {
      if (!item) continue;
      const onFulfilled = typeof item.fulfilled === "function" ? item.fulfilled : (value) => value;
      const onRejected =
        typeof item.rejected === "function"
          ? item.rejected
          : (error) => {
              throw error;
            };
      promise = promise.then(onFulfilled, onRejected);
    }
    return promise;
  };

  const axiosSend = (config, interceptors, defaults) => {
    const seed = axiosMergeConfig(axiosMergeConfig(axiosDefaults(), defaults), config);
    const pending = axiosRun(interceptors.request, seed).then((value) => {
      const current = axiosMergeConfig(axiosDefaults(), value);
      const method = String(current.method || "get").toLowerCase();
      let url = String(current.url || "");
      if (current.baseURL && !/^[a-z][a-z0-9+.-]*:\/\//i.test(url)) {
        url = String(current.baseURL).replace(/\/+$/, "") + "/" + url.replace(/^\/+/, "");
      }
      const query = axiosEncodeParams(current.params);
      if (query) url += (url.includes("?") ? "&" : "?") + query;
      const headers = axiosFlattenHeaders(current.headers, method);
      const options = {
        headers,
        method: method.toUpperCase(),
        body: method === "get" || method === "head" ? "" : axiosSerialize(current.data, headers),
      };
      if (Number(current.timeout) > 0) options.timeout = Number(current.timeout);
      if (current.maxRedirects === 0) options.redirect = 0;
      const responseType = String(current.responseType || "json").toLowerCase();
      if (responseType === "arraybuffer") options.buffer = 1;
      const result = globalThis.__pholix_host.req(url, options);
      const failure = result && result.error ? String(result.error) : "";
      const status = Number(result && result.code) || 0;
      const response = {
        data: axiosParse(result && result.content, current),
        status,
        statusText: http.STATUS_CODES[status] || "",
        headers: (result && result.headers) || {},
        config: current,
        request: null,
      };
      if (failure || status === 0) {
        const error = new Error(failure || "Network Error");
        error.isAxiosError = true;
        error.code = "ERR_NETWORK";
        error.config = current;
        throw error;
      }
      const validate =
        typeof current.validateStatus === "function"
          ? current.validateStatus
          : (code) => code >= 200 && code < 300;
      if (!validate(status)) {
        const error = new Error("Request failed with status code " + status);
        error.isAxiosError = true;
        error.code = status >= 500 ? "ERR_BAD_RESPONSE" : "ERR_BAD_REQUEST";
        error.config = current;
        error.status = status;
        error.response = response;
        throw error;
      }
      return response;
    });
    return axiosRun(interceptors.response, pending);
  };

  const createAxios = (instanceDefaults) => {
    const defaults = axiosMergeConfig(axiosDefaults(), instanceDefaults);
    const interceptors = axiosInterceptors();
    const send = (config) => axiosSend(config, interceptors, defaults);
    const callable = (configOrUrl, config) => {
      const merged =
        typeof configOrUrl === "string"
          ? Object.assign({}, config, { url: configOrUrl })
          : configOrUrl || {};
      return send(merged).then((response) => response.data);
    };
    callable.defaults = defaults;
    callable.interceptors = {
      request: axiosManager(interceptors.request),
      response: axiosManager(interceptors.response),
    };
    callable.request = send;
    for (const method of axiosMethods) {
      if (method === "get" || method === "delete" || method === "head" || method === "options") {
        callable[method] = (url, config) =>
          callable(Object.assign({}, config, { url, method }));
      } else {
        callable[method] = (url, data, config) =>
          callable(Object.assign({}, config, { url, method, data }));
      }
    }
    callable.create = (extra) => createAxios(axiosMergeConfig(defaults, extra));
    return callable;
  };

  const axios = createAxios();
  axios.isAxiosError = (payload) => !!(payload && payload.isAxiosError);
  axios.all = (promises) => Promise.all(promises);
  axios.spread = (callback) => (values) => callback.apply(null, values);
  axios.default = axios;
  axios.__esModule = true;

  // 进程内运行时不允许启动子进程：异步/同步调用抛出可捕获错误，spawnSync 返回失败状态。
  const childProcessError = (name) =>
    new Error("child_process." + name + " 在 pholix 进程内运行时不可用（不允许启动子进程）");
  const childProcess = {
    spawn: () => {
      throw childProcessError("spawn");
    },
    exec: () => {
      throw childProcessError("exec");
    },
    execFile: () => {
      throw childProcessError("execFile");
    },
    fork: () => {
      throw childProcessError("fork");
    },
    execSync: () => {
      throw childProcessError("execSync");
    },
    execFileSync: () => {
      throw childProcessError("execFileSync");
    },
    spawnSync: () => ({
      status: null,
      signal: null,
      stdout: "",
      stderr: "",
      output: [],
      pid: 0,
      error: childProcessError("spawnSync"),
    }),
  };

  globalThis.__pholix_node = {
    assert,
    axios,
    child_process: childProcess,
    stream,
    util,
    TextEncoder,
    TextDecoder,
    buffer: {
      Buffer,
      base64Decode,
      base64Encode,
      hexDecode,
      hexEncode,
      constants: { MAX_STRING_LENGTH: 0x1fffffe8, MAX_LENGTH: 0x1fffffe8 },
    },
    Buffer,
    EventEmitter,
    base64Decode,
    base64Encode,
    crypto,
    events: Object.assign(EventEmitter, { EventEmitter }),
    hexDecode,
    hexEncode,
    http,
    https: http,
    os,
    path,
    process,
    querystring,
    timers,
    tty,
    dns,
    net,
    tls,
    async_hooks: asyncHooks,
    module: nodeModule,
    worker_threads: workerThreads,
    url,
    utf8Bytes,
    utf8String,
    zlib,
    fs,
    "fs/promises": fs.promises,
  };
})();
