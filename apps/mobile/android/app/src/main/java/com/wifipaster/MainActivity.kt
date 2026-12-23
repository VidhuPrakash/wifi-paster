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
    if (savedInstanceState == null) takeShared(intent)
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
    Phone.io.execute { Phone.attempt { Core.request("pull") } }
  }

  /** The Share menu. Files wait for a tap on a device; text goes to the clipboard everywhere. */
  @Suppress("DEPRECATION")
  private fun takeShared(intent: Intent) {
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
    val text = intent.getCharSequenceExtra(Intent.EXTRA_TEXT)?.toString() ?: return
    Phone.writeClipboard(this, text)
    if (Phone.running) Phone.send(text, false) else Phone.sharedText = text
  }
}
