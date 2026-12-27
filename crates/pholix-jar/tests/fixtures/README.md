# 测试夹具

`catvod-demo.dex` 只含一个类 `com.github.catvod.spider.Demo`（`extends com.github.catvod.crawler.Spider`），
用于验证 `pholix-jar` 的进程内 DEX 宿主：宿主原生表提供 `Spider` 基类、`OkHttp.string`、
`android.util.Base64`，夹具本身不含这些类。

源码在 `demo.java.txt`；用 JDK 8 目标 + Android build-tools `d8` 生成（`Spider`/`OkHttp`/`Base64`
只作编译桩放进 `--lib`，不进 DEX）：

```bash
javac -source 8 -target 8 -d classes Spider.java OkHttp.java Base64.java Demo.java
# 把 Spider/OkHttp/Base64 的 class 打成 spider-stub.jar
d8 --lib spider-stub.jar --output out classes/com/github/catvod/spider/Demo.class
cp out/classes.dex catvod-demo.dex
```

`catvod-okhttp.dex` 只含 `com.github.catvod.spider.OkHttpDemo`（源码 `okhttp-demo.java.txt`），
验证宿主提供的 `okhttp3.*` 最小同步客户端（`OkHttpClient`/`Request$Builder`/`RequestBody`/
`MediaType`/`Call`/`Response`/`ResponseBody`）经 `pholix-net` 发出真实 HTTP 请求。
`okhttp3/*` 与 `Spider` 同样只作编译桩放进 `--lib`，不进 DEX。

`catvod-gson.dex` 只含 `com.github.catvod.spider.GsonDemo`（源码 `gson-demo.java.txt`），
验证宿主提供的 `com.google.gson.*`（`JsonParser`/`JsonElement`/`JsonObject`/`JsonArray`/
`JsonPrimitive`/`Gson`）与 `com.github.catvod.utils.Json` 最小 shim：解析、`getAs*`、
`JsonArray` 增强 for 迭代、`keySet` 迭代、`addProperty`/`add`/`remove` 与 `fromJson`/`toJson`。
`com.google.gson.*`、`Json` 与 `Spider` 同样只作编译桩放进 `--lib`，不进 DEX。
