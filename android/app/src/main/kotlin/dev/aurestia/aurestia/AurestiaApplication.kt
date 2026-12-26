package dev.aurestia.aurestia

import android.Manifest
import android.app.Activity
import android.app.Application
import android.content.pm.PackageManager
import android.os.Build
import android.os.Bundle
import dev.aurestia.bridge.Core
import dev.aurestia.bridge.CoreClient
import dev.aurestia.bridge.Platform
import dev.aurestia.playback.ExoAudioBackend
import dev.aurestia.playback.PlaybackHost
import java.lang.ref.WeakReference

class AurestiaApplication : Application(), PlaybackHost {
    private var visible: WeakReference<Activity>? = null
    override val backend by lazy { ExoAudioBackend(this, ::notifications) }
    override val core: CoreClient by lazy { Core(this, backend, Platform(this)) }

    override fun onCreate() {
        super.onCreate()
        registerActivityLifecycleCallbacks(object : ActivityLifecycleCallbacks {
            override fun onActivityResumed(activity: Activity) { visible = WeakReference(activity) }
            override fun onActivityPaused(activity: Activity) { if (visible?.get() === activity) visible = null }
            override fun onActivityCreated(activity: Activity, state: Bundle?) = Unit
            override fun onActivityStarted(activity: Activity) = Unit
            override fun onActivityStopped(activity: Activity) = Unit
            override fun onActivitySaveInstanceState(activity: Activity, out: Bundle) = Unit
            override fun onActivityDestroyed(activity: Activity) = Unit
        })
    }

    private fun notifications() {
        if (Build.VERSION.SDK_INT < 33) return
        val activity = visible?.get() ?: return
        val permission = Manifest.permission.POST_NOTIFICATIONS
        val prefs = getSharedPreferences("notifications", MODE_PRIVATE)
        if (prefs.getBoolean("asked", false) || checkSelfPermission(permission) == PackageManager.PERMISSION_GRANTED) return
        prefs.edit().putBoolean("asked", true).apply()
        activity.requestPermissions(arrayOf(permission), 210)
    }
}
