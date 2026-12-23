package com.wifipaster

import android.content.ClipData
import android.content.ClipboardManager
import android.content.ContentValues
import android.content.Context
import android.net.ConnectivityManager
import android.net.Uri
import android.os.Environment
import android.provider.MediaStore
import android.provider.OpenableColumns
import java.io.File
import java.net.Inet4Address
import java.util.UUID
import java.util.concurrent.Executors
import org.json.JSONObject

/** State shared by the service, the activity and the JS module. */
object Phone {
  /** Everything that can block on the network or the disk. */
  val io = Executors.newCachedThreadPool()

  @Volatile var running = false
  @Volatile var offer: JSONObject? = null
  @Volatile var percent: Int? = null
  @Volatile var note = ""
  /** From the Share menu, waiting for the person to confirm. */
  @Volatile var sharedText: String? = null
  @Volatile var sharedFiles: List<Uri> = emptyList()

  private var handled = 0L

  fun prefs(context: Context) = context.getSharedPreferences("wifipaster", Context.MODE_PRIVATE)

  /**
   * Android only lets the focused app read the clipboard. Only a fresh copy is sent: an old one
   * must not replace something newer on another device just because the app was opened.
   */
  fun readClipboard(context: Context, asked: Boolean) {
    if (!running) return
    val clip = context.getSystemService(ClipboardManager::class.java).primaryClip ?: return
    if (clip.itemCount == 0) return
    val at = clip.description.timestamp
    if (!asked && (at <= handled || System.currentTimeMillis() - at > 120_000)) return
    handled = at
    val text = clip.getItemAt(0).coerceToText(context)?.toString() ?: return
    val secret =
        clip.description.extras?.getBoolean("android.content.extra.IS_SENSITIVE") == true
    send(text, secret)
  }

  fun send(text: String, secret: Boolean) {
    if (text.isEmpty()) return
    io.execute { attempt { Core.request("clipboard", "text" to text, "secret" to secret) } }
  }

  fun writeClipboard(context: Context, text: String) {
    context
        .getSystemService(ClipboardManager::class.java)
        .setPrimaryClip(ClipData.newPlainText("WifiPaster", text))
  }

  fun attempt(work: () -> Unit) {
    try {
      work()
    } catch (e: Exception) {
      note = e.message ?: e.toString()
    }
  }

  fun incoming(context: Context) = File(context.filesDir, "incoming")

  /** Move verified files from private storage into Downloads/WifiPaster. */
  fun publish(context: Context, saved: List<File>) {
    val root = incoming(context)
    for (file in saved.flatMap { it.walkTopDown().filter(File::isFile).toList() }) {
      val folder = file.parentFile!!.relativeTo(root).path
      val values =
          ContentValues().apply {
            put(MediaStore.Downloads.DISPLAY_NAME, file.name)
            put(
                MediaStore.Downloads.RELATIVE_PATH,
                "${Environment.DIRECTORY_DOWNLOADS}/WifiPaster/$folder")
            put(MediaStore.Downloads.IS_PENDING, 1)
          }
      val resolver = context.contentResolver
      val target = resolver.insert(MediaStore.Downloads.EXTERNAL_CONTENT_URI, values)!!
      resolver.openOutputStream(target)!!.use { out -> file.inputStream().use { it.copyTo(out) } }
      resolver.update(
          target, ContentValues().apply { put(MediaStore.Downloads.IS_PENDING, 0) }, null, null)
      file.delete()
    }
    saved.forEach { it.deleteRecursively() }
  }

  /**
   * The core sends paths, so copy what was picked into the cache first.
   * ponytail: needs free space equal to the files; pass file descriptors if that hurts.
   */
  fun sendFiles(context: Context, uris: List<Uri>, to: String) {
    val outbox = File(context.cacheDir, "outbox/${UUID.randomUUID()}")
    try {
      note = "Preparing ${uris.size} file(s)"
      val paths =
          uris.mapIndexed { i, uri ->
            // Anything but content: could point at this app's own private files.
            require(uri.scheme == "content") { "cannot send this kind of file" }
            val folder = File(outbox, "$i").apply { mkdirs() }
            val target = File(folder, fileName(context, uri))
            context.contentResolver.openInputStream(uri)!!.use { input ->
              target.outputStream().use { input.copyTo(it) }
            }
            target.path
          }
      note = "Sending to $to"
      Core.request("send", "paths" to paths, "to" to to)
      note = "Sent to $to"
    } finally {
      percent = null
      outbox.deleteRecursively()
    }
  }

  /** The name comes from another app: keep only a bare file name. */
  private fun fileName(context: Context, uri: Uri): String {
    val name =
        context.contentResolver
            .query(uri, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)
            ?.use { if (it.moveToFirst()) it.getString(0) else null }
    val bare = File(name ?: "").name
    return if (bare.isEmpty() || bare == "." || bare == "..") "file" else bare
  }

  fun address(context: Context): String {
    val net = context.getSystemService(ConnectivityManager::class.java)
    return net.getLinkProperties(net.activeNetwork)
        ?.linkAddresses
        ?.firstOrNull { it.address is Inet4Address }
        ?.address
        ?.hostAddress ?: ""
  }
}
