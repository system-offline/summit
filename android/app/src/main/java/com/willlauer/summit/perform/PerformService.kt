package com.willlauer.summit.perform

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.Context
import android.content.Intent
import android.content.pm.ServiceInfo
import android.os.PowerManager
import com.willlauer.summit.MainActivity
import com.willlauer.summit.SummitApp
import kotlinx.coroutines.Job
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.launch

/**
 * Tells Android that a Perform session is running, from [Perform.start] to [Perform.end], so it neither freezes nor stops
 * the app while the screen is off or another app is in front. It holds no state: the session is [Perform]. While a deck
 * plays it also keeps the processor awake (the controller and its lights go through the app).
 */
class PerformService : Service() {
    private var lock: PowerManager.WakeLock? = null
    private var watch: Job? = null

    override fun onBind(intent: Intent?) = null

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        getSystemService(NotificationManager::class.java).createNotificationChannel(NotificationChannel(CHANNEL, "Perform", NotificationManager.IMPORTANCE_LOW))
        val open = PendingIntent.getActivity(this, 0, Intent(this, MainActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_SINGLE_TOP), PendingIntent.FLAG_IMMUTABLE)
        val n = Notification.Builder(this, CHANNEL).setSmallIcon(android.R.drawable.ic_media_play).setContentTitle("Perform is running")
            .setContentText("Tap to go back to the decks").setContentIntent(open).setOngoing(true).build()
        runCatching { startForeground(1701, n, ServiceInfo.FOREGROUND_SERVICE_TYPE_MEDIA_PLAYBACK) }
            .onFailure { Perform.lastError.value = "Android may stop the mix in the background: ${it.message}" }
        if (!Perform.running.value) { stopSelf(); return START_NOT_STICKY }  // ended before this arrived
        if (watch == null) {
            val l = (getSystemService(POWER_SERVICE) as PowerManager).newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "summit:perform").apply { setReferenceCounted(false) }
            lock = l
            @Suppress("WakelockTimeout")  // held exactly while a deck plays
            watch = (application as SummitApp).scope.launch {
                Perform.snap.map { x -> x.s.decks.any { it.playing } }.distinctUntilChanged().collect { if (it) l.acquire() else l.release() }
            }
        }
        return START_NOT_STICKY
    }

    override fun onDestroy() { watch?.cancel(); lock?.release(); super.onDestroy() }

    companion object {
        private const val CHANNEL = "perform"
        fun start(ctx: Context) { runCatching { ctx.startForegroundService(Intent(ctx, PerformService::class.java)) }
            .onFailure { Perform.lastError.value = "Android may stop the mix in the background: ${it.message}" } }
        /** Asked of the service itself, not stopService: stopping one Android has only just been asked to start in front crashes the app. */
        fun stop(ctx: Context) { runCatching { ctx.startService(Intent(ctx, PerformService::class.java)) } }
    }
}
