package com.wifipaster

import android.content.Intent
import android.net.Uri
import android.os.Bundle
import com.facebook.react.ReactActivity
import com.facebook.react.ReactActivityDelegate
import com.facebook.react.defaults.DefaultNewArchitectureEntryPoint.fabricEnabled
import com.facebook.react.defaults.DefaultReactActivityDelegate

class MainActivity : ReactActivity() {

  /**
   * Returns the name of the main component registered from JavaScript. This is used to schedule
   * rendering of the component.
   */
  override fun getMainComponentName(): String = "WifiPaster"

  /**
   * Returns the instance of the [ReactActivityDelegate]. We use [DefaultReactActivityDelegate]
   * which allows you to enable New Architecture with a single boolean flags [fabricEnabled]
   */
  override fun createReactActivityDelegate(): ReactActivityDelegate =
      DefaultReactActivityDelegate(this, mainComponentName, fabricEnabled)

  override fun onCreate(savedInstanceState: Bundle?) {
    super.onCreate(null)
    // Not again when Android rebuilds the screen with the old intent.
    val fromRecents = intent.flags and Intent.FLAG_ACTIVITY_LAUNCHED_FROM_HISTORY != 0
    if (savedInstanceState == null && !fromRecents) takeShared(intent)
    // Left switched on, but the system or an update stopped it.
    if (!Phone.running && Phone.prefs(this).getBoolean("on", false)) SyncService.start(this)
  }

  override fun onNewIntent(intent: Intent) {
    super.onNewIntent(intent)
    takeShared(intent)
  }

  override fun onWindowFocusChanged(hasFocus: Boolean) {
    super.onWindowFocusChanged(hasFocus)
    if (!hasFocus || !Phone.running) return
    Phone.readClipboard(this, false)
  }

  /** The Share menu. Nothing is sent until the person taps in the app. */
  private fun takeShared(intent: Intent) {
    // Another app chose what is in here; a bad one must not take the sync service down.
    Phone.attempt { readShared(intent) }
  }

  @Suppress("DEPRECATION")
  private fun readShared(intent: Intent) {
    if (intent.action != Intent.ACTION_SEND && intent.action != Intent.ACTION_SEND_MULTIPLE) return
    val files: List<Uri> =
        if (intent.action == Intent.ACTION_SEND_MULTIPLE) {
          intent.getParcelableArrayListExtra<Uri>(Intent.EXTRA_STREAM) ?: emptyList()
        } else {
          listOfNotNull(intent.getParcelableExtra<Uri>(Intent.EXTRA_STREAM))
        }
    if (files.isNotEmpty()) {
      Phone.sharedFiles = files.filter { it.scheme == "content" }
      return
    }
    Phone.sharedText = intent.getCharSequenceExtra(Intent.EXTRA_TEXT)?.toString()
  }
}
