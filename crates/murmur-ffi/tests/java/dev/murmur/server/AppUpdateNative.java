package dev.murmur.server;

import java.io.ByteArrayOutputStream;
import java.io.IOException;
import java.io.OutputStream;
import java.nio.file.Files;
import java.nio.file.Path;

// tests/jni_library.rs: the D233 app update natives through a real JVM, as the
// Android shell's AppUpdateNative (Kotlin) declares them.
// Args: <server config JSON> <cache> <file JSON> <dest> <part>.
// Prints one result a line: check, download, "PROGRESS <last>", copy, "SAME
// <copied bytes are the file's>", copy into a stream that throws.
public final class AppUpdateNative {
    static native String nativeCheck(String server, String cache, String current, boolean fetch);
    static native String nativeDownload(String server, String file, String dest, String part, Object listener);
    static native String nativeCopy(String file, String src, OutputStream to);

    public static final class Listener {
        long last = -1;
        public void onProgress(long n) { last = n; }
        public boolean isCancelled() { return false; }
    }

    public static void main(String[] a) throws IOException {
        System.loadLibrary("murmur_ffi");
        System.out.println(nativeCheck(a[0], a[1], "0.0.1", true));
        Listener l = new Listener();
        System.out.println(nativeDownload(a[0], a[2], a[3], a[4], l));
        System.out.println("PROGRESS " + l.last);
        ByteArrayOutputStream to = new ByteArrayOutputStream();
        System.out.println(nativeCopy(a[2], a[3], to));
        System.out.println("SAME " + java.util.Arrays.equals(to.toByteArray(), Files.readAllBytes(Path.of(a[3]))));
        System.out.println(nativeCopy(a[2], a[3], new OutputStream() {
            @Override public void write(int b) throws IOException { throw new IOException("full"); }
        }));
    }
}
