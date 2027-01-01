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
import java.time.LocalDate
import java.util.concurrent.TimeUnit
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.withContext
import org.json.JSONArray
import org.json.JSONObject
import systems.thoughtfull.commonplace.core.Mobile

data class Peer(
    val device: String, val synced: Long, val error: String, val name: String? = null,
    val attachmentMode: String? = null, val attachmentsComplete: Boolean = false, val attachmentsSynced: Long = 0,
) {
    val displayName get() = name ?: "Peer " + device.take(10)
}
data class Space(
    val id: String, val name: String, val peers: List<Peer>,
    val attachmentMode: String = "on-demand", val total: Int = 0, val available: Int = 0, val unconfirmed: Int = 0,
) {
    // A metadata exchange finishes before the separate file exchange starts.
    fun caughtUp(started: Long) = peers.isEmpty() || (
        (attachmentMode != "full" || available == total) &&
            peers.all { it.synced >= started && (total == 0 ||
                (it.attachmentsSynced >= started && (it.attachmentMode != "full" || it.attachmentsComplete))) }
        )
}
data class Attachment(val blob: String, val name: String, val mime: String, val size: Long, val available: Boolean,
    val sourceUrl: String? = null,
)
data class Article(
    val url: String, val authors: List<String>, val publishedOn: String?, val capturedAt: Long,
) {
    val byline get() = listOfNotNull(authors.joinToString(", ").ifBlank { null }, publishedOn)
        .joinToString("  ·  ")
}
data class Status(
    val captureSpace: String, val device: String, val network: String,
    val generation: Long, val spaces: List<Space>,
) {
    fun spaceName(id: String) = spaces.find { it.id == id }?.name ?: id.take(8)
}
data class Note(
    val id: String, val space: String, val body: String, val title: String,
    val inbox: Boolean, val modified: Long, val version: String,
    val kind: String, val status: String, val scheduled: String?, val due: String?,
    val project: String?, val blocker: String?, val waiting: String?,
    val completed: Boolean, val planning: Boolean, val archived: Boolean, val trashed: Boolean,
    val links: List<String>, val section: String?, val completedOn: String?,
    val series: String?, val recurrenceOn: String?, val skipped: Boolean, val comment: String?,
    val recurrence: Rule?, val journal: String?, val entryOn: String?,
    val questions: String, val prompts: String, val answers: String,
    val suspended: Boolean, val reviewOn: String?, val reviewDate: String?,
    val created: Long, val attachment: Attachment? = null, val highlight: PdfHighlight? = null,
    val article: Article? = null, val owner: String? = null,
) {
    val work get() = kind == "task" || kind == "project"
    val opensInPreview get() = article != null || (body.contains("![") && links.any {
        body.contains("![[$it") || body.contains("](commonplace:note/$it")
    })
    fun previewSource(markdown: String): String {
        if (kind != "memo" && attachment == null && article == null) return markdown
        // Keep first-line pictures, which the plain-text heading cannot show.
        return if (markdown.substringBefore('\n').contains("![")) markdown else markdown.substringAfter('\n', "")
    }
    val displayTitle get() = title.ifBlank { "Untitled" }
    val uri get() = "commonplace:note/$id"
}

internal fun <T> JSONObject.objects(field: String, read: (JSONObject) -> T): List<T> {
    val items = getJSONArray(field)
    return List(items.length()) { read(items.getJSONObject(it)) }
}

internal fun JSONObject.text(key: String) =
    if (isNull(key)) null else optString(key).takeIf { it.isNotBlank() }

internal fun JSONObject.note() = Note(
    getString("id"), getString("space"), getString("body"), getString("title"),
    getBoolean("inbox"), getLong("modified"), getString("version"),
    text("kind") ?: "memo", text("status") ?: "active", text("scheduled-on"), text("due-on"),
    text("project"), text("blocked-by"), text("waiting-for"),
    optBoolean("completed"), optBoolean("planning"), optBoolean("archived"), optBoolean("trashed"),
    optJSONArray("links")?.let { values -> List(values.length()) { values.getString(it) } }.orEmpty(),
    text("section"), text("completed-on"),
    text("series"), text("recurrence-on"), optBoolean("skipped"), text("comment"),
    if (text("kind") == "series") Rule.read(this) else null, text("journal"), text("entry-on"),
    optJSONArray("questions")?.toString() ?: "[]", optJSONArray("prompts")?.toString() ?: "[]",
    optJSONObject("answers")?.toString() ?: "{}",
    optBoolean("suspended"), text("review-on"), text("review-date"), getLong("created"),
    if (text("kind") == "file") Attachment(
        getString("blob"), getString("file-name"), text("file-mime") ?: "application/octet-stream",
        getLong("file-size"), optBoolean("file-available"), text("source-url"),
    ) else null,
    PdfHighlight.read(this),
    if (text("kind") == "article") Article(
        text("source-url").orEmpty(),
        optJSONArray("authors")?.let { names -> List(names.length()) { names.getString(it) } }.orEmpty(),
        text("published-on"), optLong("captured-at"),
    ) else null,
    text("owner"),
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

    internal suspend fun copyClipboard(markdown: String) =
        withContext(Dispatchers.IO) { native.copyClipboard(markdown) }

    internal suspend fun importClipboard(note: Note, bytes: ByteArray, image: Boolean) =
        withContext(Dispatchers.IO) { native.importClipboard(note.id, note.space, bytes, image) }

    suspend fun status(): Status = with(weekly("status")) {
        Status(
            getString("default"), getString("device"), getString("network"), getLong("generation"),
            objects("spaces") { space ->
                val files = space.optJSONObject("attachments")
                Space(space.getString("id"), space.getString("name"), space.objects("peers") {
                    Peer(it.getString("device"), it.optLong("synced"), it.optString("error"), it.text("name"),
                        it.text("attachment-mode"), it.optBoolean("attachments-complete"), it.optLong("attachments-synced"))
                }, space.text("attachment-mode") ?: "on-demand", files?.optInt("total") ?: 0,
                    files?.optInt("available") ?: 0, files?.optInt("unconfirmed") ?: 0)
            },
        )
    }
    suspend fun list(
        view: String = "all", space: String? = null, text: String = "",
        kind: String? = null, project: String? = null, backlinks: String? = null,
        series: String? = null, journal: String? = null, kinds: List<String>? = null,
        inInbox: Boolean? = null, entryFrom: String? = null, entryThrough: String? = null,
        linkPicker: Boolean = false,
    ) = call("list", "today" to LocalDate.now().toString(), "view" to view, "space" to space, "query" to text.trim().ifEmpty { null },
        "link-picker" to linkPicker,
        "kind" to kind, "project" to project, "backlinks" to backlinks,
        "series" to series, "journal" to journal, "kinds" to kinds?.let(::JSONArray), "inbox" to inInbox,
        "entry-from" to entryFrom, "entry-through" to entryThrough).objects("notes") { it.note() }

    suspend fun create(kind: String, body: String, project: String? = null, space: String? = null) =
        call("create", "today" to LocalDate.now().toString(), "kind" to kind, "body" to body, "project" to project,
            "space" to space).note()
    suspend fun convert(id: String, kind: String) =
        call("convert", "id" to id, "kind" to kind).note()
    suspend fun move(id: String, space: String) =
        call("move", "id" to id, "space" to space).note()
    suspend fun copy(id: String) = call("copy", "id" to id).note()
    suspend fun reorder(id: String, direction: String) =
        call("reorder", "id" to id, "direction" to direction).note()

    // Omitted fields keep their values. Explicit nulls clear dates and typed links.
    suspend fun update(id: String, vararg changes: Pair<String, Any?>) =
        call("update", "id" to id, "today" to LocalDate.now().toString(),
            *changes.map { (field, value) -> field to (value ?: JSONObject.NULL) }.toTypedArray()).note()

    suspend fun capture(body: String) = call("capture", "body" to body).note()
    suspend fun importFile(path: File, name: String = path.name, mime: String? = null, body: String? = null) =
        call("import_file", "path" to path.absolutePath, "name" to name, "mime" to mime, "body" to body).note()
    suspend fun openFile(id: String, localOnly: Boolean = false) =
        File(call("open_file", "id" to id, "local-only" to localOnly).getString("path"))
    suspend fun attachmentMode(space: String, mode: String) {
        call("attachment_mode", "space" to space, "mode" to mode)
    }
    suspend fun get(id: String) = call("get", "id" to id).note()
    suspend fun resolve(ids: List<String>) = ids.distinct().mapNotNull {
        try { get(it) } catch (_: IllegalStateException) { null }
    }.associateBy { it.id }
    suspend fun edit(id: String, body: String, version: String) =
        call("edit", "id" to id, "body" to body, "expected" to version).note()
    suspend fun triage(id: String, version: String, body: String, decision: String, vararg fields: Pair<String, Any?>) =
        call("triage", "id" to id, "expected" to version, "body" to body, "decision" to decision,
            "today" to LocalDate.now().toString(),
            *fields.map { (field, value) -> field to (value ?: JSONObject.NULL) }.toTypedArray()).note()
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
        scheduleRoutine(this)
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
                if (library.status().spaces.all { it.caughtUp(started) }) {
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
