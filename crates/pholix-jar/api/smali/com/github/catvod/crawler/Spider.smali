.class public abstract Lcom/github/catvod/crawler/Spider;
.super Ljava/lang/Object;
.source "Spider.java"

# direct methods
.method public constructor <init>()V
    .locals 0
    invoke-direct {p0}, Ljava/lang/Object;-><init>()V
    return-void
.end method

.method public static safeDns()Lokhttp3/Dns;
    .locals 1
    sget-object v0, Lokhttp3/Dns;->SYSTEM:Lokhttp3/Dns;
    return-object v0
.end method

# virtual methods
.method public action(Ljava/lang/String;)Ljava/lang/String;
    .locals 1
    const-string v0, "{}"
    return-object v0
.end method

.method public categoryContent(Ljava/lang/String;Ljava/lang/String;ZLjava/util/HashMap;)Ljava/lang/String;
    .locals 1
    const-string v0, "{\"list\":[]}"
    return-object v0
.end method

.method public client()Lokhttp3/OkHttpClient;
    .locals 1
    new-instance v0, Lokhttp3/OkHttpClient$Builder;
    invoke-direct {v0}, Lokhttp3/OkHttpClient$Builder;-><init>()V
    invoke-virtual {v0}, Lokhttp3/OkHttpClient$Builder;->build()Lokhttp3/OkHttpClient;
    move-result-object v0
    return-object v0
.end method

.method public destroy()V
    .locals 0
    return-void
.end method

.method public detailContent(Ljava/util/List;)Ljava/lang/String;
    .locals 1
    const-string v0, "{\"list\":[]}"
    return-object v0
.end method

.method public homeContent(Z)Ljava/lang/String;
    .locals 1
    const-string v0, "{\"class\":[]}"
    return-object v0
.end method

.method public homeVideoContent()Ljava/lang/String;
    .locals 1
    const-string v0, "{\"list\":[]}"
    return-object v0
.end method

.method public init(Landroid/content/Context;)V
    .locals 0
    return-void
.end method

.method public init(Landroid/content/Context;Ljava/lang/String;)V
    .locals 0
    invoke-virtual {p0, p1}, Lcom/github/catvod/crawler/Spider;->init(Landroid/content/Context;)V
    return-void
.end method

.method public playerContent(Ljava/lang/String;Ljava/lang/String;Ljava/util/List;)Ljava/lang/String;
    .locals 1
    const-string v0, "{}"
    return-object v0
.end method

.method public searchContent(Ljava/lang/String;Z)Ljava/lang/String;
    .locals 1
    const-string v0, "1"
    invoke-virtual {p0, p1, p2, v0}, Lcom/github/catvod/crawler/Spider;->searchContent(Ljava/lang/String;ZLjava/lang/String;)Ljava/lang/String;
    move-result-object v0
    return-object v0
.end method

.method public searchContent(Ljava/lang/String;ZLjava/lang/String;)Ljava/lang/String;
    .locals 1
    const-string v0, "{\"list\":[]}"
    return-object v0
.end method
