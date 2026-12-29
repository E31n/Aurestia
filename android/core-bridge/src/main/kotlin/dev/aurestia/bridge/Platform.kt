package dev.aurestia.bridge

import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent as Broadcast
import android.content.IntentFilter
import android.net.ConnectivityManager
import android.net.Network as Link
import android.net.NetworkCapabilities
import android.net.Uri
import android.os.BatteryManager
import android.os.Build
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import android.util.Base64
import java.io.ByteArrayOutputStream
import java.io.File
import java.security.KeyStore
import java.util.TimeZone
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec
import kotlinx.serialization.encodeToString
import uniffi.au_ffi.Device
import uniffi.au_ffi.MusicSink

class Platform(context: Context) : Device, AutoCloseable {
    private val app = context.applicationContext
    private val connectivity = app.getSystemService(ConnectivityManager::class.java)!!
    private val power = app.getSystemService(BatteryManager::class.java)!!
    private val data = app.noBackupFilesDir
    private val prefs by lazy { app.getSharedPreferences("vault", Context.MODE_PRIVATE) }
    private val key by lazy {
        val alias = "aurestia.secrets"
        val store = KeyStore.getInstance("AndroidKeyStore").apply { load(null) }
        store.getKey(alias, null) as? SecretKey ?: KeyGenerator.getInstance(
            KeyProperties.KEY_ALGORITHM_AES, "AndroidKeyStore"
        ).run {
            init(KeyGenParameterSpec.Builder(alias, KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT)
                .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
                .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
                .build())
            generateKey()
        }
    }

    override fun folders(): String {
        val logs = File(data, "logs").apply { mkdirs() }
        return contractJson.encodeToString(Dirs(data.absolutePath, app.cacheDir.absolutePath, logs.absolutePath))
    }
    override fun name(): String = Build.MODEL
    override fun utcOffset(at: Long) = TimeZone.getDefault().getOffset(at) / 60000

    // A nullable string distinguishes an unavailable Keystore from a valid JSON null.
    override fun secret(key: String): String? = runCatching {
        val saved = prefs.getString(key, null) ?: return "null"
        val bytes = Base64.decode(saved, Base64.NO_WRAP)
        val cipher = Cipher.getInstance("AES/GCM/NoPadding")
        cipher.init(Cipher.DECRYPT_MODE, this.key, GCMParameterSpec(128, bytes, 0, 12))
        cipher.updateAAD(key.toByteArray())
        contractJson.encodeToString(cipher.doFinal(bytes, 12, bytes.size - 12).decodeToString())
    }.getOrNull()

    override fun save(key: String, value: String?): Boolean = runCatching {
        if (value == null) return prefs.edit().remove(key).commit()
        val cipher = Cipher.getInstance("AES/GCM/NoPadding")
        cipher.init(Cipher.ENCRYPT_MODE, this.key)
        cipher.updateAAD(key.toByteArray())
        val bytes = cipher.iv + cipher.doFinal(value.toByteArray())
        prefs.edit().putString(key, Base64.encodeToString(bytes, Base64.NO_WRAP)).commit()
    }.getOrDefault(false)

    override fun chosen(uri: String, limit: Long): ByteArray? = runCatching {
        val document = Uri.parse(uri)
        if (document.scheme != "content") return null
        app.contentResolver.openInputStream(document)?.use { input ->
            val out = ByteArrayOutputStream()
            val buffer = ByteArray(8192)
            while (true) {
                val n = input.read(buffer)
                if (n < 0) break
                if (out.size().toLong() + n > limit) return null
                out.write(buffer, 0, n)
            }
            out.toByteArray()
        }
    }.getOrNull()

    override fun scanMusic(roots: List<String>, sink: MusicSink): String? =
        sink.use { scanAndroidMusic(app, roots, it) }

    override fun musicCover(uri: String): ByteArray? = embeddedMusicCover(app, Uri.parse(uri))

    internal fun network(): String {
        val state = when {
            connectivity.activeNetwork == null -> Network.Offline
            connectivity.isActiveNetworkMetered -> Network.Metered
            else -> Network.Unmetered
        }
        return contractJson.encodeToString(state)
    }

    internal fun battery(): String {
        val percent = power.getIntProperty(BatteryManager.BATTERY_PROPERTY_CAPACITY)
        return contractJson.encodeToString<Battery?>(if (percent in 0..100) Battery(percent, power.isCharging) else null)
    }

    private var listener: ((String, String) -> Unit)? = null
    @Synchronized private fun refresh() { listener?.invoke(network(), battery()) }
    private val callback = object : ConnectivityManager.NetworkCallback() {
        override fun onLost(network: Link) = refresh()
        override fun onCapabilitiesChanged(network: Link, capabilities: NetworkCapabilities) = refresh()
    }
    private val charge = object : BroadcastReceiver() {
        override fun onReceive(context: Context, intent: Broadcast) = refresh()
    }
    internal fun listen(listener: (String, String) -> Unit) {
        this.listener = listener
        connectivity.registerDefaultNetworkCallback(callback)
        app.registerReceiver(charge, IntentFilter(Broadcast.ACTION_BATTERY_CHANGED))
        refresh()
    }
    @Synchronized override fun close() {
        if (listener == null) return
        listener = null
        connectivity.unregisterNetworkCallback(callback)
        app.unregisterReceiver(charge)
    }
}
