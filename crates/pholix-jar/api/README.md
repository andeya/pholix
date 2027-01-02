# catvod-api.dex

`com.github.catvod.crawler.Spider` 与 `SpiderDebug` 的宿主侧实现，供 ART 上的 CatVod JAR
插件继承。CatVod 系客户端（TVBox/FongMi 等）由 APK 提供这两个类并作为 JAR `DexClassLoader`
的父加载器；宿主不提供时，站点类在链接阶段就找不到父类。

- 方法名、签名、默认返回值对齐 FongMi/TV 的 `catvod` 模块（`crawler/Spider.java`）：
  `init(Context)` / `init(Context, String)`（转给前者）/ `homeContent` / `homeVideoContent` /
  `categoryContent` / `detailContent` / `searchContent`×2 / `playerContent` / `action` / `destroy`，
  以及载荷直接调用的 `client()`（默认 `OkHttpClient`）与 `safeDns()`（`Dns.SYSTEM`）。
  `SpiderDebug.log` 写 `System.out` / 栈，真机上经 logcat 可见。
- 为什么不能只给壳用到的入口：加固载荷（饭太硬 `ftyshinidie.guard` 解密出的 dex）里的站点类
  自己会 `super.init(Context)`、`Spider.client()`、`Spider.safeDns()`；真机日志里
  `NoSuchMethodError: No super method init(Landroid/content/Context;)V` 就是宿主缺这些方法。
- 源码是同目录 `smali/` 下的 smali 文本（不是 Java/Kotlin 源码），由 smali 汇编得到：
  `java -cp smali.jar:dexlib2.jar:antlr-runtime.jar:guava.jar:jcommander.jar:util.jar org.jf.smali.Main assemble smali -o catvod-api.dex`
  （`org.smali:*:2.5.2` 的 jar）。
- 加载方式：`rune.toml` 的 `[rune-dist.android] dex` 把它注入 APK（`classes2.dex`），`Spider` 进应用类加载器，
  与 TV 客户端一致；`art.rs` 另内嵌一份，仅在 APK 缺注入时用 `InMemoryDexClassLoader` 兜底（此时加固壳站点起不来）。

## host-deps.dex

加固载荷（`ftyshinidie.guard` 解密后的 dex）静态引用 TVBox 运行时提供的第三方库；
真机崩溃日志给出第一条：`com.github.catvod.spider.merge.jt.<clinit>` →
`NoClassDefFoundError: okhttp3.ConnectionPool`。

- 组成：`okhttp 3.14.9` + `okio 1.17.6`（Java 版，不含 Kotlin 依赖）+ `gson 2.11.0` +
  `sardine-android 0.9`（JitPack AAR 里的 `classes.jar`，WebDAV 站点用）+ 其依赖
  `simple-xml 2.7.1`，用 `d8 --min-api 26` 合成为一个 dex（1 MB，964 个类）。
  清单以载荷 dex 的外部引用为准：`dexdump` 载荷后按 `Lcom/...` 前缀统计即可。
- 生成：`d8 --min-api 26 --output out okhttp-3.14.9.jar okio-1.17.6.jar gson-2.11.0.jar sardine-classes.jar simple-xml-2.7.1.jar`，
  产物改名为 `host-deps.dex`。
- 注入：同上，作为 `classes3.dex` 进 APK，使宿主类在应用类加载器里可见——TVBox/FongMi 也是把它们打进 APK 的 dex。
它依赖运行时的 Cronet 引擎
  不是加 dex 能补的，暂不提供- 载荷还引用 `com.thegrizzlylabs.sardineandroid`（WebDAV 站点）与
  `com.google.net.cronet.okhttptransport`（一处），尚未补齐；用到这些类的站点会报
  `NoClassDefFoundError`，其余站点不受影响。
