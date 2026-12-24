package dev.murmur.admin;

// Single-file source launch:
// `java -Djava.library.path=DIR JniAdmin.java <cfgJson> <cfgJsonTemplate> <cacheDir>`.
// Mirrors apps/murmur-android/JNI_CONTRACT.md "Admin API": static natives on
// dev.murmur.admin.NativeAdmin. Prints one answer per line (never the secret).
public class JniAdmin {
    public static void main(String[] args) {
        System.loadLibrary("murmur_ffi");
        String cfg = args[0];
        String template = args[1]; // "TOKEN" is replaced by the new key's secret
        System.out.println(NativeAdmin.nativeAdminWhoami(cfg));
        System.out.println(NativeAdmin.nativeAdminListKeys(cfg));
        String created = NativeAdmin.nativeAdminCreateKey(cfg, " phone ", false);
        String secret = field(created, "secret");
        System.out.println(created.replace(secret, "<SECRET>") + " LEN " + secret.length());
        String phone = template.replace("TOKEN", secret);
        System.out.println(NativeAdmin.nativeAdminWhoami(phone));
        System.out.println(NativeAdmin.nativeAdminListKeys(phone));
        System.out.println(NativeAdmin.nativeAdminRevokeKey(cfg, field(created, "id")));
        System.out.println(NativeAdmin.nativeAdminWhoami(phone));
        System.out.println(NativeAdmin.nativeAdminWhoami(null));
        System.out.println(NativeAdmin.nativeAdminCreateKey(cfg, null, true));
        // Team dictionary: the admin's edit cache and a reader's cache.
        String edits = args[2] + "/edits.json";
        String reads = args[2] + "/reads.json";
        System.out.println(NativeAdmin.nativeTeamDictionaryAdd(cfg, edits, "Quillon", ""));
        System.out.println(NativeAdmin.nativeTeamDictionaryRefresh(cfg, reads));
        System.out.println(NativeAdmin.nativeTeamDictionaryCached(cfg, reads));
        System.out.println(NativeAdmin.nativeTeamDictionaryRemove(cfg, edits, "quillon"));
        System.out.println(NativeAdmin.nativeTeamDictionaryAdd(cfg, edits, null, ""));
        System.out.println(NativeAdmin.nativeOrgSetupRefresh(cfg, args[2] + "/setup.json"));
        String plugins = args[2] + "/plugins-cache.json";
        System.out.println(NativeAdmin.nativeServerPlugins(cfg, plugins, true));
        System.out.println(NativeAdmin.nativeServerPlugins(cfg, plugins, false));
        // Sign-in is off on this server.
        String device = "synthetic-device-id-0001";
        System.out.println(NativeAdmin.nativeSignIn(cfg, "sk-LEAKCHECK-a", device, null));
        System.out.println(NativeAdmin.nativeSignIn(cfg, null, device, "phone"));
        System.out.println(NativeAdmin.nativeOrg("{\"do\":\"split\",\"address\":\"murmur.example.lan:8080\"}"));
    }

    /** First `"name":"value"` in a JSON string (enough for this test). */
    static String field(String json, String name) {
        String k = "\"" + name + "\":\"";
        int i = json.indexOf(k);
        if (i < 0) throw new RuntimeException("no " + name + " in " + json);
        int s = i + k.length();
        return json.substring(s, json.indexOf('"', s));
    }
}

class NativeAdmin {
    static native String nativeAdminWhoami(String serverConfigJson);
    static native String nativeAdminListKeys(String serverConfigJson);
    static native String nativeAdminCreateKey(String serverConfigJson, String name, boolean admin);
    static native String nativeAdminRevokeKey(String serverConfigJson, String id);
    static native String nativeTeamDictionaryCached(String serverConfigJson, String cachePath);
    static native String nativeTeamDictionaryRefresh(String serverConfigJson, String cachePath);
    static native String nativeTeamDictionaryAdd(String serverConfigJson, String cachePath, String word, String replacement);
    static native String nativeTeamDictionaryRemove(String serverConfigJson, String cachePath, String word);
    static native String nativeOrgSetupRefresh(String serverConfigJson, String cachePath);
    static native String nativeServerPlugins(String serverConfigJson, String cachePath, boolean fetch);
    static native String nativeSignIn(String serverConfigJson, String aiKey, String deviceId, String deviceName);
    static native String nativeOrg(String request);
}
