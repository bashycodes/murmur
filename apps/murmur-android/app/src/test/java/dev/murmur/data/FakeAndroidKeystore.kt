package dev.murmur.data

import android.security.keystore.KeyGenParameterSpec
import java.io.InputStream
import java.io.OutputStream
import java.security.Key
import java.security.KeyStoreSpi
import java.security.Provider
import java.security.ProviderException
import java.security.SecureRandom
import java.security.Security
import java.security.cert.Certificate
import java.security.spec.AlgorithmParameterSpec
import java.util.Collections
import java.util.Date
import java.util.Enumeration
import java.util.concurrent.ConcurrentHashMap
import javax.crypto.KeyGenerator
import javax.crypto.KeyGeneratorSpi
import javax.crypto.SecretKey

/** The "AndroidKeyStore" provider Robolectric lacks, for tests that go through the app's own [AndroidKeystoreKeys]. */
class FakeAndroidKeystore : Provider("AndroidKeyStore", 1.0, "JVM tests") {
    init {
        put("KeyStore.AndroidKeyStore", Store::class.java.name)
        put("KeyGenerator.AES", Gen::class.java.name)
    }

    class Gen : KeyGeneratorSpi() {
        private lateinit var alias: String
        override fun engineInit(random: SecureRandom?) = Unit
        override fun engineInit(params: AlgorithmParameterSpec, random: SecureRandom?) { alias = (params as KeyGenParameterSpec).keystoreAlias }
        override fun engineInit(keysize: Int, random: SecureRandom?) = Unit
        override fun engineGenerateKey(): SecretKey {
            if (broken(alias)) throw ProviderException("keystore")
            return KeyGenerator.getInstance("AES", "SunJCE").apply { init(256) }.generateKey().also { KEYS[alias] = it }
        }
    }

    class Store : KeyStoreSpi() {
        override fun engineGetKey(alias: String, password: CharArray?): Key? = if (broken(alias)) throw ProviderException("keystore") else KEYS[alias]
        override fun engineDeleteEntry(alias: String) { KEYS.remove(alias) }
        override fun engineLoad(stream: InputStream?, password: CharArray?) = Unit
        override fun engineContainsAlias(alias: String) = alias in KEYS
        override fun engineAliases(): Enumeration<String> = Collections.enumeration(KEYS.keys)
        override fun engineSize() = KEYS.size
        override fun engineIsKeyEntry(alias: String) = alias in KEYS
        override fun engineIsCertificateEntry(alias: String) = false
        override fun engineGetCertificate(alias: String): Certificate? = null
        override fun engineGetCertificateChain(alias: String): Array<Certificate>? = null
        override fun engineGetCertificateAlias(cert: Certificate?): String? = null
        override fun engineGetCreationDate(alias: String): Date? = null
        override fun engineSetKeyEntry(alias: String, key: Key?, password: CharArray?, chain: Array<out Certificate>?) = Unit
        override fun engineSetKeyEntry(alias: String, key: ByteArray?, chain: Array<out Certificate>?) = Unit
        override fun engineSetCertificateEntry(alias: String, cert: Certificate?) = Unit
        override fun engineStore(stream: OutputStream?, password: CharArray?) = Unit
    }

    companion object {
        private val KEYS: MutableMap<String, SecretKey> = ConcurrentHashMap()
        /** Every use fails, as on a phone whose Keystore is broken. */
        @Volatile var broken = false
        /** Only this key's use fails. */
        @Volatile var brokenAlias: String? = null
        private fun broken(alias: String) = broken || alias == brokenAlias

        fun install() { remove(); Security.addProvider(FakeAndroidKeystore()) }
        fun remove() { broken = false; brokenAlias = null; KEYS.clear(); Security.removeProvider("AndroidKeyStore") }
    }
}
