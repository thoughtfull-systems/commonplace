package systems.thoughtfull.commonplace

import android.app.Application
import android.content.Context
import android.content.Intent
import android.content.pm.ShortcutInfo
import android.content.pm.ShortcutManager
import android.graphics.drawable.Icon
import android.util.Log
import androidx.work.Constraints
import androidx.work.CoroutineWorker
import androidx.work.ExistingPeriodicWorkPolicy
import androidx.work.NetworkType
import androidx.work.PeriodicWorkRequestBuilder
import androidx.work.WorkManager
import androidx.work.WorkerParameters
import java.io.File
import java.util.concurrent.TimeUnit
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.withContext
import org.json.JSONObject
import systems.thoughtfull.commonplace.core.Mobile

data class Peer(val device: String, val synced: Long, val error: String)
data class Space(val id: String, val name: String, val peers: List<Peer>)
data class Status(
    val captureSpace: String, val device: String, val network: String,
    val generation: Long, val spaces: List<Space>,
) {
    fun spaceName(id: String) = spaces.find { it.id == id }?.name ?: id.take(8)
}
data class Memo(
    val id: String, val space: String, val body: String, val title: String,
    val inbox: Boolean, val modified: Long, val version: String,
) {
    val uri get() = "commonplace:note/$id"
}

private fun <T> JSONObject.objects(field: String, read: (JSONObject) -> T): List<T> {
    val items = getJSONArray(field)
    return List(items.length()) { read(items.getJSONObject(it)) }
}

private fun JSONObject.note() = Memo(
    getString("id"), getString("space"), getString("body"), getString("title"),
    getBoolean("inbox"), getLong("modified"), getString("version"),
)

// Opening the database and all bridge calls run off the Android main thread.
class Library(directory: File) : AutoCloseable {
    override fun close() = native.close()
    private val native by lazy { Mobile(directory.absolutePath) }

    suspend fun call(op: String, vararg args: Pair<String, Any?>) = withContext(Dispatchers.IO) {
        val request = JSONObject().put("op", op)
        args.forEach { (key, value) -> if (value != null) request.put(key, value) }
        val reply = JSONObject(native.request(request.toString()))
        if (reply.has("error")) error(reply.getString("error"))
        reply
    }

    suspend fun status(): Status = with(call("status")) {
        Status(
            getString("default"), getString("device"), getString("network"), getLong("generation"),
            objects("spaces") { space ->
                Space(space.getString("id"), space.getString("name"), space.objects("peers") {
                    Peer(it.getString("device"), it.optLong("synced"), it.optString("error"))
                })
            },
        )
    }
    suspend fun list(inbox: Boolean, space: String?, text: String) =
        call("list", "space" to space, "inbox" to true.takeIf { inbox },
            "query" to text.trim().ifEmpty { null }).objects("notes") { it.note() }

    suspend fun capture(body: String) = call("capture", "body" to body).note()
    suspend fun get(id: String) = call("get", "id" to id).note()
    suspend fun edit(id: String, body: String, version: String) =
        call("edit", "id" to id, "body" to body, "expected" to version).note()
    suspend fun process(id: String, inbox: Boolean) =
        call("process", "id" to id, "inbox" to inbox).note()
}

class Commonplace : Application() {
    val library by lazy { Library(File(noBackupFilesDir, "library")) }

    override fun onCreate() {
        super.onCreate()
        val shortcuts = getSystemService(ShortcutManager::class.java)
        if (shortcuts != null && shortcuts.dynamicShortcuts.none { it.id == "capture" }) {
            val shortcut = ShortcutInfo.Builder(this, "capture")
                .setShortLabel(getString(R.string.quick_capture))
                .setIcon(Icon.createWithResource(this, applicationInfo.icon))
                .setIntent(Intent(this, CaptureActivity::class.java).setAction(Intent.ACTION_VIEW))
                .build()
            shortcuts.addDynamicShortcuts(listOf(shortcut))
        }
        val request = PeriodicWorkRequestBuilder<SyncWorker>(15, TimeUnit.MINUTES)
            .setConstraints(Constraints.Builder().setRequiredNetworkType(NetworkType.CONNECTED).build())
            .build()
        WorkManager.getInstance(this)
            .enqueueUniquePeriodicWork("sync", ExistingPeriodicWorkPolicy.KEEP, request)
    }
}

// The Rust runtime also syncs on writes and while the process is active. When Android
// starts just a worker, keep it alive while the asynchronous exchange is in flight.
class SyncWorker(context: Context, params: WorkerParameters) : CoroutineWorker(context, params) {
    override suspend fun doWork(): Result {
        val library = (applicationContext as Commonplace).library
        var lock: android.net.wifi.WifiManager.MulticastLock? = null
        return try {
            val started = System.currentTimeMillis()
            if (library.status().spaces.all { it.peers.isEmpty() }) return Result.success()
            lock = discoveryLock(applicationContext)
            library.call("sync")
            repeat(20) {
                delay(1000)
                if (library.status().spaces.all { space -> space.peers.all { it.synced >= started } }) {
                    return Result.success()
                }
            }
            // An offline peer is normal. The next scheduled pass will try again.
            Result.success()
        } catch (cancelled: CancellationException) {
            throw cancelled
        } catch (e: Exception) {
            Log.w("Commonplace", "Failed background sync", e)
            Result.retry()
        } finally {
            lock?.release()
        }
    }
}
