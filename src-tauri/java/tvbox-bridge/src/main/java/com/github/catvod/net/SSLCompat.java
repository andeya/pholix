package com.github.catvod.net;

import java.io.IOException;
import java.net.InetAddress;
import java.net.Socket;
import java.security.cert.X509Certificate;
import javax.net.ssl.HttpsURLConnection;
import javax.net.ssl.SSLContext;
import javax.net.ssl.SSLSocket;
import javax.net.ssl.SSLSocketFactory;
import javax.net.ssl.X509TrustManager;

public class SSLCompat extends SSLSocketFactory {

    private SSLSocketFactory factory;

    public SSLCompat() {
        try {
            SSLContext context = SSLContext.getInstance("TLS");
            context.init(null, new X509TrustManager[]{TM}, null);
            factory = context.getSocketFactory();
        } catch (Exception e) {
            factory = (SSLSocketFactory) SSLSocketFactory.getDefault();
        }
    }

    @Override public String[] getDefaultCipherSuites() { return factory.getDefaultCipherSuites(); }
    @Override public String[] getSupportedCipherSuites() { return factory.getSupportedCipherSuites(); }

    @Override public Socket createSocket(Socket s, String host, int port, boolean autoClose) throws IOException { return factory.createSocket(s, host, port, autoClose); }
    @Override public Socket createSocket(String host, int port) throws IOException { return factory.createSocket(host, port); }
    @Override public Socket createSocket(String host, int port, InetAddress local, int localPort) throws IOException { return factory.createSocket(host, port, local, localPort); }
    @Override public Socket createSocket(InetAddress host, int port) throws IOException { return factory.createSocket(host, port); }
    @Override public Socket createSocket(InetAddress host, int port, InetAddress local, int localPort) throws IOException { return factory.createSocket(host, port, local, localPort); }

    public static final X509TrustManager TM = new X509TrustManager() {
        @Override public void checkClientTrusted(X509Certificate[] chain, String authType) {}
        @Override public void checkServerTrusted(X509Certificate[] chain, String authType) {}
        @Override public X509Certificate[] getAcceptedIssuers() { return new X509Certificate[]{}; }
    };
}
