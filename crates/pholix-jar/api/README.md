# catvod-api.dex

`com.github.catvod.crawler.Spider` 与 `SpiderDebug` 的宿主侧最小实现，供 ART 上的
CatVod JAR 插件继承：加固 JAR 的 `BaseSpiderGuard extends com.github.catvod.crawler.Spider`，
TVBox/FongMi 也是由宿主 APK 提供这些类（见其 `build.gradle:apiJar` 与
`RuntimeModule.SPIDER_LOADER`）。宿主不提供时，站点类在链接阶段就找不到父类。

- 方法名与签名对齐 `BaseSpiderGuard` 实际调用的 11 个入口
  （`init`/`homeContent`/`homeVideoContent`/`categoryContent`/`detailContent`/
  `searchContent`×2/`playerContent`/`action`/`destroy`），默认返回空串，等真实实现覆盖。
- 由 smali 汇编得到（`org.jf.smali.Main assemble`），不是 Java/Kotlin 源码；
  重新生成：把同目录说明里的 smali 交给 smali.jar 汇编即可。
- 加载方式：`art.rs` 用 `include_bytes!` 内嵌，进程内建一个 `InMemoryDexClassLoader`
  作为所有 JAR `DexClassLoader` 的父加载器，不依赖 APK assets 打包。
