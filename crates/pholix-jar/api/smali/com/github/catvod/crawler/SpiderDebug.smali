.class public Lcom/github/catvod/crawler/SpiderDebug;
.super Ljava/lang/Object;
.source "SpiderDebug.java"

# direct methods
.method public constructor <init>()V
    .locals 0
    invoke-direct {p0}, Ljava/lang/Object;-><init>()V
    return-void
.end method

.method public static log(Ljava/lang/String;)V
    .locals 2
    if-eqz p0, :done
    sget-object v0, Ljava/lang/System;->out:Ljava/io/PrintStream;
    invoke-virtual {v0, p0}, Ljava/io/PrintStream;->println(Ljava/lang/String;)V
    :done
    return-void
.end method

.method public static log(Ljava/lang/String;Ljava/lang/String;[Ljava/lang/Object;)V
    .locals 1
    if-eqz p1, :done
    invoke-static {p1, p2}, Ljava/lang/String;->format(Ljava/lang/String;[Ljava/lang/Object;)Ljava/lang/String;
    move-result-object v0
    invoke-static {v0}, Lcom/github/catvod/crawler/SpiderDebug;->log(Ljava/lang/String;)V
    :done
    return-void
.end method

.method public static log(Ljava/lang/Throwable;)V
    .locals 0
    if-eqz p0, :done
    invoke-virtual {p0}, Ljava/lang/Throwable;->printStackTrace()V
    :done
    return-void
.end method
