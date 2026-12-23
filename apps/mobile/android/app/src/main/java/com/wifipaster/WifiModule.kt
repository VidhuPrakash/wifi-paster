package com.wifipaster

import android.app.Activity
import android.content.Intent
import android.net.Uri
import com.facebook.react.bridge.ActivityEventListener
import com.facebook.react.bridge.Promise
import com.facebook.react.bridge.ReactApplicationContext
import com.google.mlkit.vision.codescanner.GmsBarcodeScanning
import org.json.JSONArray
import org.json.JSONObject

private const val PICK = 4711

class WifiModule(context: ReactApplicationContext) :
    NativeWifiPasterSpec(context), ActivityEventListener {
  private var picking: Pair<String, Promise>? = null

  init {
    context.addActivityEventListener(this)
  }

  private val app
    get() = reactApplicationContext

  private fun work(promise: Promise, block: () -> Any?) {
    Phone.io.execute {
      try {
        // Kotlin's "no value" is not one React Native can carry.
        promise.resolve(block().takeUnless { it == Unit })
      } catch (e: Exception) {
        promise.reject("wifipaster", e.message ?: e.toString())
      }
    }
  }

  override fun start(promise: Promise) = work(promise) { SyncService.start(app) }

  override fun stop(promise: Promise) = work(promise) { SyncService.stop(app) }

  override fun state(promise: Promise) =
      work(promise) {
        val shared =
            Phone.sharedFiles.size.let { if (it > 0) "$it file(s)" else null }
        JSONObject()
            .put("on", Phone.running)
            .put(
                "devices",
                if (Phone.running) Core.request("devices").getJSONArray("devices") else JSONArray())
            .put("offer", Phone.offer ?: JSONObject.NULL)
            .put("percent", Phone.percent ?: JSONObject.NULL)
            .put("note", Phone.note)
            .put("shared", shared ?: JSONObject.NULL)
            .put("sharedText", Phone.sharedText?.take(200) ?: JSONObject.NULL)
            .toString()
      }

  override fun pair(code: String, ip: String, promise: Promise) =
      work(promise) { Core.request("pair", "code" to code, "ip" to ip).getString("name") }

  override fun showCode(promise: Promise) =
      work(promise) { Core.request("code", "ip" to Phone.address(app)).toString() }

  override fun scan(promise: Promise) {
    val activity = app.currentActivity ?: return promise.reject("wifipaster", "open the app first")
    GmsBarcodeScanning.getClient(activity)
        .startScan()
        .addOnSuccessListener { promise.resolve(it.rawValue ?: "") }
        .addOnCanceledListener { promise.resolve("") }
        .addOnFailureListener {
          promise.reject("wifipaster", "scanner not available, type the code instead")
        }
  }

  override fun remove(name: String, promise: Promise) =
      work(promise) { Core.request("remove", "name" to name).let { null } }

  override fun sendClipboard(promise: Promise) {
    app.runOnUiQueueThread {
      Phone.readClipboard(app, true)
      promise.resolve(null)
    }
  }

  override fun answer(id: Double, accept: Boolean, promise: Promise) {
    SyncService.answer(id.toLong(), accept)
    promise.resolve(null)
  }

  override fun sendSharedText(promise: Promise) {
    Phone.sendSharedText(app)
    promise.resolve(null)
  }

  override fun dropShared(promise: Promise) {
    Phone.sharedText = null
    Phone.sharedFiles = emptyList()
    promise.resolve(null)
  }

  /** Sends what was shared to the app, or else asks which files. */
  override fun send(to: String, promise: Promise) {
    val shared = Phone.sharedFiles
    if (shared.isNotEmpty()) {
      return work(promise) {
        Phone.sendFiles(app, shared, to)
        Phone.sharedFiles = emptyList() // kept on failure, to try again
      }
    }
    val activity = app.currentActivity ?: return promise.reject("wifipaster", "open the app first")
    picking?.second?.resolve(null)
    picking = to to promise
    val intent =
        Intent(Intent.ACTION_OPEN_DOCUMENT)
            .addCategory(Intent.CATEGORY_OPENABLE)
            .setType("*/*")
            .putExtra(Intent.EXTRA_ALLOW_MULTIPLE, true)
    activity.startActivityForResult(intent, PICK)
  }

  override fun onActivityResult(activity: Activity, requestCode: Int, resultCode: Int, data: Intent?) {
    if (requestCode != PICK) return
    val (to, promise) = picking ?: return
    picking = null
    val uris = mutableListOf<Uri>()
    data?.clipData?.let { clip -> repeat(clip.itemCount) { uris.add(clip.getItemAt(it).uri) } }
    if (uris.isEmpty()) data?.data?.let { uris.add(it) }
    if (resultCode != Activity.RESULT_OK || uris.isEmpty()) return promise.resolve(null)
    work(promise) { Phone.sendFiles(app, uris, to) }
  }

  override fun onNewIntent(intent: Intent) {}
}
