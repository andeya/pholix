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

`catvod-hostapi.dex` 只含 `com.github.catvod.spider.HostApiDemo`（源码 `hostapi-demo.java.txt`），
验证 `GsonBuilder` 链式配置、`Gson.toJsonTree`、普通对象字段反射序列化（含 boolean 字段与
`@SerializedName`）、`Gson.fromJson(json, Bean.class)` 反射反序列化、`android.net.Uri`（解析/编解码/Builder）
与 `android.os.Handler`/`Looper`（`post` 同步执行 Runnable）；并覆盖 Java 8 常用 API 垫片：
`String.replaceAll`/`replaceFirst`、`Comparator.comparing(...).reversed()` + `List.sort`、
`Stream.filter/map/anyMatch` + `Collectors.joining(",")`、`Collections.EMPTY_LIST.size()`，以及
`com.github.catvod.utils.Json` 的 `link`/`safeString`/`isObj`/`isEmpty`。`@SerializedName` 注解类只作编译桩放进 `--lib`。
`com.google.gson.*`、`android.net.Uri`、`android.os.*`、`com.github.catvod.utils.Json` 与 `Spider` 只作编译桩放进 `--lib`，不进 DEX。

`catvod-net.dex` 只含 `com.github.catvod.spider.CatvodNetDemo`（源码 `net-demo.java.txt`），
端到端验证 CatVod 宿主工具：`com.github.catvod.utils.Crypto`（`md5`/`sha256`/`randomUrlSafe`/`aes` GCM 与 CBC/
`decryptAesCbc`/`newDigest`）、`com.github.catvod.utils.Local`（set/get/delete 内存存储）、
`com.github.catvod.utils.UriUtil`（`resolve`/`scheme`/`host`/`path`/`stripQueryAndFragment`/`getName`）与
`com.github.catvod.net.Net`（`get`/`get(url, headers)`/`post`/`req`/`json`/`session`/`cached`/`peek`/
`invalidateCache`/`setCookie`/`getCookie`/`close`，请求打到测试内的本地 HTTP 服务）。
`Crypto`/`Local`/`UriUtil`/`Net`、`android.util.Base64`、`com.google.gson.*` 与 `Spider` 只作编译桩放进 `--lib`，不进 DEX。

`catvod-net-advanced.dex` 只含 `com.github.catvod.spider.NetAdvancedDemo`（源码 `net-advanced-demo.java.txt`），
端到端验证 `Net` 高级同步面：`NetOptions.from` 与全部 getter（默认值/`getCharset`/`getHeader`/`getMaxBytes`/
`getSize`/`getThreads` 等）、`Net.request` 返回 `Net$Result`（公开字段 `code`/`headers`/`body`/`error` 直接 `iget`，
`text()`/`json(NetOptions)`/`parts(NetOptions)`）、`Net.reqParts`、`Net.batch`（`Result[]` 与 limit/非法项校验）、
`Net.map`（`Net$Mapper` lambda 与 limit 校验）、失败/已关闭会话的 failure `Result` 与 `NetOptions.from`/`getBuffer`
的 `IllegalArgumentException`；请求打到测试内的本地 HTTP 服务。`Net`/`NetOptions`/`Net$Result`、`com.google.gson.*` 与
`Spider` 只作编译桩放进 `--lib`，不进 DEX（编译同 `catvod-net.dex` 的 javac + d8 流程）。

`catvod-util.dex` 只含 `com.github.catvod.spider.UtilDemo`（源码 `util-demo.java.txt`），
验证 `com.github.catvod.utils.Util` 宿主垫片：静态字段 `OKHTTP`/`CHROME`/`URL_SAFE` 与静态方法
`base64`（String/byte[] 与标志位）/`decode`/`hex2byte`/`containOrMatch`（包含或整串正则）/`substring`/`getIp`。
`Util`、`com.google.gson.*` 与 `Spider` 只作编译桩放进 `--lib`，不进 DEX。

`real_community_jar_loads_and_answers_home` 默认 `#[ignore]`，用环境变量指定真实社区 jar：
`PHOLIX_TEST_JAR=<jar 路径>`、`PHOLIX_TEST_JAR_API=csp_<类名>`、可选 `PHOLIX_TEST_JAR_EXT=<init 的 extend>`。
