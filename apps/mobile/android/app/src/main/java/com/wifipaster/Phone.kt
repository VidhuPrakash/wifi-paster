package com.wifipaster

import android.content.ClipData
import android.content.ClipboardManager
import android.content.ContentValues
import android.content.Context
import android.media.MediaScannerConnection
import android.net.ConnectivityManager
import android.net.NetworkCapabilities
import android.net.Uri
import android.os.Build
import android.os.Environment
import android.provider.MediaStore
import android.provider.OpenableColumns
import java.io.File
import java.net.Inet4Address
import java.util.UUID
import java.util.concurrent.Executors
import org.json.JSONObject

private const val LABEL = "WifiPaster"

/** State shared by the service, the activity and the JS module. */
object Phone {
  /** Everything that can block on the network or the disk. */
  val io = Executors.newCachedThreadPool()
  /** Start and stop must happen in the order asked. */
  val lifecycle = Executors.newSingleThreadExecutor()
  /** Moving big files must not hold up clipboard events. */
  val files = Executors.newSingleThreadExecutor()

  @Volatile var running = false
  @Volatile var offer: JSONObject? = null
  @Volatile var percent: Int? = null
  @Volatile var note = ""
  /** From the Share menu, waiting for a tap: another app must not send on its own. */
  @Volatile var sharedText: String? = null
  @Volatile var sharedFiles: List<Uri> = emptyList()

  fun prefs(context: Context) = context.getSharedPreferences("wifipaster", Context.MODE_PRIVATE)

  /** When the app gets the screen, or the person taps the button. */
  fun readClipboard(context: Context, asked: Boolean) {
    if (!running) return
    io.execute {
      attempt { submitClipboard(context, asked) }
      // Always, whatever was on the clipboard: something may have been copied elsewhere.
      attempt { Core.request("pull") }
    }
  }

  /**
   * Android only lets the focused app read the clipboard; otherwise this finds nothing. A recent
   * copy is sent. An older one is only reported, with its time, so that nothing older from another
   * device replaces it. Not for the screen's thread: it may ask another app for the data.
   */
  fun submitClipboard(context: Context, asked: Boolean) {
    val clip = context.getSystemService(ClipboardManager::class.java).primaryClip ?: return
    if (clip.itemCount == 0) return
    // What this app put there came from another device or was already sent.
    if (!asked && clip.description.label == LABEL) return
    val now = System.currentTimeMillis()
    val at = if (asked) now else clip.description.timestamp
    val how = if (asked) "again" else if (now - at > 120_000) "seen" else "fresh"
    val secret =
        clip.description.extras?.getBoolean("android.content.extra.IS_SENSITIVE") == true
    val text = clip.getItemAt(0).coerceToText(context)?.toString()
    if (!text.isNullOrEmpty()) send(text, secret, at, how)
  }

  fun send(text: String, secret: Boolean, at: Long, how: String) {
    Core.request("clipboard", "text" to text, "secret" to secret, "at" to at, "how" to how)
  }

  fun writeClipboard(context: Context, text: String) {
    context
        .getSystemService(ClipboardManager::class.java)
        .setPrimaryClip(ClipData.newPlainText(LABEL, text))
  }

  /** The person tapped to send what they shared. */
  fun sendSharedText(context: Context) {
    val text = sharedText ?: return
    sharedText = null
    writeClipboard(context, text)
    io.execute { attempt { send(text, false, System.currentTimeMillis(), "again") } }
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
  fun publish(context: Context) {
    val root = incoming(context)
    var failed = 0
    for (top in root.listFiles().orEmpty()) {
      // ".wifipaster-*.part" is a transfer still arriving.
      if (top.name.startsWith(".wifipaster-")) continue
      for (file in top.walkBottomUp()) {
        if (file.isDirectory) file.delete() // only succeeds once empty
        else if (runCatching { publishOne(context, root, file) }.isFailure) failed++
      }
    }
    // Kept, and tried again at the next start or transfer.
    if (failed > 0) note = "$failed file(s) could not be saved to Downloads yet"
  }

  private fun publishOne(context: Context, root: File, file: File) {
    val folder = file.parentFile!!.relativeTo(root).path
    if (Build.VERSION.SDK_INT < 29) return publishToFolder(context, folder, file)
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
    try {
      resolver.openOutputStream(target)!!.use { out -> file.inputStream().use { it.copyTo(out) } }
      resolver.update(
          target, ContentValues().apply { put(MediaStore.Downloads.IS_PENDING, 0) }, null, null)
    } catch (e: Exception) {
      resolver.delete(target, null, null)
      throw e
    }
    file.delete()
  }

  /** Android 9 has no MediaStore.Downloads: write the file there ourselves, never over another. */
  @Suppress("DEPRECATION")
  private fun publishToFolder(context: Context, folder: String, file: File) {
    val downloads = Environment.getExternalStoragePublicDirectory(Environment.DIRECTORY_DOWNLOADS)
    val dir = File(downloads, "WifiPaster/$folder").apply { mkdirs() }
    val dot = if (file.extension.isEmpty()) "" else ".${file.extension}"
    var target = File(dir, file.name)
    var n = 2
    while (target.exists()) target = File(dir, "${file.nameWithoutExtension}-${n++}$dot")
    try {
      file.copyTo(target)
    } catch (e: Exception) {
      target.delete()
      throw e
    }
    MediaScannerConnection.scanFile(context, arrayOf(target.path), null, null)
    file.delete()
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
    // Replace what a computer cannot store, or the whole batch is refused.
    val bare =
        File(name ?: "").name.replace(Regex("[<>:\"/\\\\|?*\\x00-\\x1f]"), "_").trimEnd('.', ' ')
    return bare.ifEmpty { "file" }
  }

  fun address(context: Context): String {
    val net = context.getSystemService(ConnectivityManager::class.java)
    // Prefer Wi-Fi: a VPN or mobile data address cannot be reached from the network.
    @Suppress("DEPRECATION")
    val wifi =
        net.allNetworks.firstOrNull {
          net.getNetworkCapabilities(it)?.run {
            hasTransport(NetworkCapabilities.TRANSPORT_WIFI) &&
                !hasTransport(NetworkCapabilities.TRANSPORT_VPN)
          } == true
        }
    return net.getLinkProperties(wifi ?: net.activeNetwork)
        ?.linkAddresses
        ?.firstOrNull { it.address is Inet4Address }
        ?.address
        ?.hostAddress ?: ""
  }
}
