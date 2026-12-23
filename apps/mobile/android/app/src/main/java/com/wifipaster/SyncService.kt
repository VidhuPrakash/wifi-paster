package com.wifipaster

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.content.pm.ServiceInfo
import android.net.ConnectivityManager
import android.net.Network
import android.net.wifi.WifiManager
import android.os.Build
import android.os.IBinder
import android.os.PowerManager
import android.text.format.Formatter
import java.io.File
import org.json.JSONObject

private const val ANSWER = "com.wifipaster.ANSWER"
private const val QUIET = "sync"
private const val LOUD = "offers"

/** Keeps this phone reachable while switched on. */
class SyncService : Service() {
  private lateinit var multicast: WifiManager.MulticastLock
  private lateinit var awake: PowerManager.WakeLock
  @Volatile private var stopping = false

  /** Copies may have happened while the phone slept or was off this network. */
  private fun pull() =
      Phone.io.execute {
        // If the app is opening, let it read the phone's own clipboard first.
        Thread.sleep(1_500)
        if (Phone.running) Phone.attempt { Core.request("pull") }
      }

  private val screenOn =
      object : BroadcastReceiver() {
        override fun onReceive(context: Context, intent: Intent) {
          pull()
        }
      }
  private val networkUp =
      object : ConnectivityManager.NetworkCallback() {
        override fun onAvailable(network: Network) {
          pull()
        }
      }

  override fun onBind(intent: Intent?): IBinder? = null

  override fun onCreate() {
    val notifications = getSystemService(NotificationManager::class.java)
    notifications.createNotificationChannel(
        NotificationChannel(QUIET, "Sync is on", NotificationManager.IMPORTANCE_LOW))
    notifications.createNotificationChannel(
        NotificationChannel(LOUD, "Incoming files", NotificationManager.IMPORTANCE_HIGH))
    val allowed = showOngoing()

    multicast =
        applicationContext.getSystemService(WifiManager::class.java).createMulticastLock("wifipaster")
    multicast.acquire()
    awake =
        getSystemService(PowerManager::class.java)
            .newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "wifipaster:transfer")
    awake.setReferenceCounted(false)
    if (!allowed) return stopSelf()

    Phone.lifecycle.execute {
      if (stopping) return@execute
      try {
        File(cacheDir, "outbox").deleteRecursively()
        // Half-finished transfers. Complete ones not yet saved are kept.
        Phone.incoming(this)
            .listFiles { f -> f.name.startsWith(".wifipaster-") }
            ?.forEach { it.deleteRecursively() }
        Core.request(
            "start",
            "dir" to filesDir.path,
            "name" to Build.MODEL,
            "downloads" to Phone.incoming(this).path)
        Phone.running = true
        Phone.note = ""
        // Before anything is fetched: a copy made while we were stopped must not be lost.
        Phone.attempt { Phone.submitClipboard(this, false) }
        registerReceiver(screenOn, IntentFilter(Intent.ACTION_SCREEN_ON))
        getSystemService(ConnectivityManager::class.java).registerDefaultNetworkCallback(networkUp)
        Phone.files.execute { Phone.attempt { Phone.publish(this) } }
        Phone.io.execute { listen() }
      } catch (e: Exception) {
        // Stop fully, so that switching on tries again.
        Phone.note = "Could not start: ${e.message}"
        stopSelf()
      }
    }
  }

  /** False if Android refuses to run us from the background right now. */
  private fun showOngoing(): Boolean {
    val on = notice(QUIET, "WifiPaster is on", "Copy and files sync with your paired devices")
    return runCatching {
          if (Build.VERSION.SDK_INT >= 29) {
            startForeground(1, on.build(), ServiceInfo.FOREGROUND_SERVICE_TYPE_CONNECTED_DEVICE)
          } else {
            startForeground(1, on.build())
          }
        }
        .isSuccess
  }

  private fun listen() {
    while (!stopping) {
      Phone.attempt { handle(Core.request("next", "ms" to 500)) }
    }
  }

  private fun handle(event: JSONObject) {
    val notifications = getSystemService(NotificationManager::class.java)
    when (event.optString("t")) {
      "clip" -> Phone.writeClipboard(this, event.getString("text"))
      "offer" -> {
        Phone.offer = event
        notifications.notify("offer", event.getLong("id").toInt(), offerNotice(event))
      }
      "answered" -> {
        if (Phone.offer?.optLong("id") == event.getLong("id")) Phone.offer = null
        notifications.cancel("offer", event.getLong("id").toInt())
      }
      "progress" -> {
        val percent = event.getInt("percent")
        Phone.percent = if (percent >= 100) null else percent
        awake.acquire(30_000) // renewed while data keeps moving
      }
      "failed" -> {
        Phone.percent = null
        Phone.note = "Problem with ${event.getString("peer")}: ${event.getString("why")}"
      }
      "received" -> {
        val peer = event.getString("peer")
        Phone.percent = null
        Phone.files.execute {
          Phone.note = "Saved to Downloads/WifiPaster from $peer"
          Phone.attempt { Phone.publish(this) } // replaces the note if something failed
          notifications.notify(3, notice(LOUD, "File received", Phone.note).build())
        }
      }
    }
  }

  private fun notice(channel: String, title: String, text: String): Notification.Builder {
    val open =
        PendingIntent.getActivity(
            this, 0, Intent(this, MainActivity::class.java), PendingIntent.FLAG_IMMUTABLE)
    return Notification.Builder(this, channel)
        .setSmallIcon(android.R.drawable.stat_notify_sync)
        .setContentTitle(title)
        .setContentText(text)
        .setContentIntent(open)
  }

  private fun offerNotice(offer: JSONObject): Notification {
    val id = offer.getLong("id")
    fun button(title: String, accept: Boolean): Notification.Action {
      val intent =
          Intent(this, SyncService::class.java)
              .setAction(ANSWER)
              .putExtra("id", id)
              .putExtra("accept", accept)
      val pending =
          PendingIntent.getService(
              this,
              (id * 2).toInt() + if (accept) 1 else 0,
              intent,
              PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT)
      return Notification.Action.Builder(null, title, pending).build()
    }
    val size = Formatter.formatShortFileSize(this, offer.getLong("bytes"))
    val text = "${offer.getInt("files")} file(s), $size"
    return notice(LOUD, "${offer.getString("peer")} wants to send", text)
        .addAction(button("Accept", true))
        .addAction(button("Decline", false))
        .build()
  }

  override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
    if (intent?.action == ANSWER && !Phone.prefs(this).getBoolean("on", false)) {
      stopSelf() // a button left over from before it was switched off
      return START_NOT_STICKY
    }
    if (intent?.action == ANSWER) {
      answer(intent.getLongExtra("id", 0), intent.getBooleanExtra("accept", false))
    }
    return START_STICKY
  }

  override fun onDestroy() {
    stopping = true
    Phone.running = false
    Phone.offer?.let {
      getSystemService(NotificationManager::class.java).cancel("offer", it.optLong("id").toInt())
    }
    Phone.offer = null
    Phone.percent = null
    runCatching { unregisterReceiver(screenOn) }
    runCatching {
      getSystemService(ConnectivityManager::class.java).unregisterNetworkCallback(networkUp)
    }
    multicast.release()
    Phone.lifecycle.execute { Phone.attempt { Core.request("stop") } }
  }

  companion object {
    fun start(context: Context) {
      Phone.prefs(context).edit().putBoolean("on", true).apply()
      context.startForegroundService(Intent(context, SyncService::class.java))
    }

    fun stop(context: Context) {
      Phone.prefs(context).edit().putBoolean("on", false).apply()
      context.stopService(Intent(context, SyncService::class.java))
    }

    fun answer(id: Long, accept: Boolean) {
      Phone.offer = null
      Phone.io.execute { Phone.attempt { Core.request("answer", "id" to id, "accept" to accept) } }
    }
  }
}
