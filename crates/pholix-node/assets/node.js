// Node 内置模块的纯 JS 实现（`node:` 协议）。
//
// 覆盖的 Node 插件与 `node:` 站点 bundle 用到的子集，并且刻意保持同步/简单：
// `path`、`querystring`、`events`、`buffer`、`crypto`、`http`、`https`、`url`、`os`、`process`、
// `fs`、`zlib`、`timers`、`stream`、`assert`、`util`，以及基于宿主 HTTP 的 `axios` 最小垫片。
// `http.createServer` 不监听端口，请求由宿主直接分派到已注册的
// handler（`__pholix_http_dispatch`）；`child_process` 仍不提供。
(() => {
  if (globalThis.__pholix_node) return;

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

  class EventEmitter {
    constructor() {
      this.__events = new Map();
      this.__maxListeners = 10;
    }

    on(name, listener) {
      const list = this.__events.get(name) ?? [];
      list.push(listener);
      this.__events.set(name, list);
      return this;
    }

    addListener(name, listener) {
      return this.on(name, listener);
    }

    prependListener(name, listener) {
      const list = this.__events.get(name) ?? [];
      list.unshift(listener);
      this.__events.set(name, list);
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

    off(name, listener) {
      return this.removeListener(name, listener);
    }

    removeListener(name, listener) {
      const list = this.__events.get(name);
      if (!list) return this;
      const index = list.findIndex((item) => item === listener || item.listener === listener);
      if (index >= 0) list.splice(index, 1);
      if (list.length === 0) this.__events.delete(name);
      return this;
    }

    removeAllListeners(name) {
      if (name === undefined) this.__events.clear();
      else this.__events.delete(name);
      return this;
    }

    listeners(name) {
      return (this.__events.get(name) ?? []).map((item) => item.listener ?? item);
    }

    listenerCount(name) {
      return (this.__events.get(name) ?? []).length;
    }

    setMaxListeners(size) {
      this.__maxListeners = Number(size) || 0;
      return this;
    }

    getMaxListeners() {
      return this.__maxListeners;
    }

    emit(name, ...args) {
      const list = this.__events.get(name);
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
        removeHeader(name) {
          delete this.__headers[String(name).toLowerCase()];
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

  const process = {
    env: {},
    argv: [],
    platform: "linux",
    version: "v18.0.0-pholix",
    versions: { node: "18.0.0-pholix" },
    nextTick: (callback, ...args) => Promise.resolve().then(() => callback(...args)),
    cwd: () => "/",
    on: () => process,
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

  // 定时器：同步运行时里回调走微任务（`Promise`），`setInterval` 只触发一次以免卡死事件循环。
  const timerState = { next: 0, cancelled: new Set() };
  const scheduleTimer = (callback, args) => {
    const id = ++timerState.next;
    Promise.resolve().then(() => {
      if (timerState.cancelled.delete(id)) return;
      if (typeof callback === "function") callback(...args);
    });
    return id;
  };
  const timers = {
    setTimeout: (callback, _delay, ...args) => scheduleTimer(callback, args),
    setInterval: (callback, _delay, ...args) => scheduleTimer(callback, args),
    setImmediate: (callback, ...args) => scheduleTimer(callback, args),
    clearTimeout: (id) => timerState.cancelled.add(id),
    clearInterval: (id) => timerState.cancelled.add(id),
    clearImmediate: (id) => timerState.cancelled.add(id),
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
      const listeners = this.__events.get("data") ?? [];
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
  const pipeline = (...streams) => {
    const callback = typeof streams[streams.length - 1] === "function" ? streams.pop() : null;
    for (let index = 0; index + 1 < streams.length; index += 1) streams[index].pipe(streams[index + 1]);
    if (callback) Promise.resolve().then(() => callback(null));
    return streams[streams.length - 1];
  };
  const stream = { Stream, Readable, Writable, PassThrough, pipeline };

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
  const util = {
    format: utilFormat,
    inspect: utilInspect,
    promisify: (fn) => (...args) =>
      new Promise((resolve, reject) => {
        fn(...args, (error, value) => (error ? reject(error) : resolve(value)));
      }),
  };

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

  globalThis.__pholix_node = {
    assert,
    axios,
    stream,
    util,
    TextEncoder,
    TextDecoder,
    buffer: { Buffer, base64Decode, base64Encode, hexDecode, hexEncode },
    Buffer,
    EventEmitter,
    base64Decode,
    base64Encode,
    crypto,
    events: { EventEmitter },
    hexDecode,
    hexEncode,
    http,
    https: http,
    os,
    path,
    process,
    querystring,
    timers,
    url,
    utf8Bytes,
    utf8String,
    zlib,
    fs,
  };
})();
