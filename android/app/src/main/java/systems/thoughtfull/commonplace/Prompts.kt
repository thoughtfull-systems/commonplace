package systems.thoughtfull.commonplace

import android.Manifest
import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.os.Build
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.core.content.edit
import androidx.work.*
import java.util.concurrent.TimeUnit

private const val CHANNEL = "journal-prompts"
private const val TAG = "journal:"
private const val ALERT = 2
private val Context.preferences get() = getSharedPreferences("routine", Context.MODE_PRIVATE)

fun scheduleRoutine(context: Context) {
    WorkManager.getInstance(context).enqueueUniquePeriodicWork("routine", ExistingPeriodicWorkPolicy.KEEP,
        PeriodicWorkRequestBuilder<RoutineWorker>(15, TimeUnit.MINUTES).build())
}

@Composable
fun NotificationSetting() {
    val context = LocalContext.current
    var enabled by remember { mutableStateOf(context.preferences.getBoolean(CHANNEL, false)) }
    fun set(on: Boolean) {
        enabled = on
        context.preferences.edit { putBoolean(CHANNEL, on) }
        if (on) WorkManager.getInstance(context).enqueue(OneTimeWorkRequestBuilder<RoutineWorker>().build())
        else clearResolved(context, emptyList())
    }
    val permission = rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) { set(it) }
    Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
        Text("Notify on this device", Modifier.weight(1f))
        Switch(checked = enabled, onCheckedChange = { on ->
            if (on && Build.VERSION.SDK_INT >= 33) permission.launch(Manifest.permission.POST_NOTIFICATIONS)
            else set(on)
        })
    }
}

fun clearResolved(context: Context, prompts: List<Prompt>) {
    val manager = context.getSystemService(NotificationManager::class.java) ?: return
    val active = prompts.mapTo(mutableSetOf()) { TAG + it.id }
    manager.activeNotifications.forEach { n ->
        if (n.id == ALERT && n.tag?.startsWith(TAG) == true && n.tag !in active) manager.cancel(n.tag, ALERT)
    }
}

private fun notification(context: Context, item: Prompt): Notification {
    val flags = PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT
    val open = PendingIntent.getActivity(context, item.id.hashCode(),
        Intent(context, MainActivity::class.java).putExtra("prompt", item.id), flags)
    fun action(name: String, label: String): Notification.Action {
        val intent = Intent(context, PromptReceiver::class.java).setAction(name).putExtra("prompt", item.id)
        return Notification.Action.Builder(null, label, PendingIntent.getBroadcast(context, item.id.hashCode(), intent, flags)).build()
    }
    return Notification.Builder(context, CHANNEL)
        .setSmallIcon(R.drawable.ic_notebook_mono)
        .setContentTitle(item.title)
        .setContentText("Journal prompt  ·  " + item.time)
        .setVisibility(Notification.VISIBILITY_PRIVATE)
        .setOnlyAlertOnce(true)
        .setContentIntent(open)
        .addAction(Notification.Action.Builder(null, "Answer", open).build())
        .addAction(action("snooze", "Snooze 15m"))
        .addAction(action("skip", "Skip"))
        .build()
}

class PromptReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        val id = intent.getStringExtra("prompt") ?: return
        val work = OneTimeWorkRequestBuilder<RoutineWorker>()
            .setInputData(workDataOf("prompt" to id, "action" to intent.action)).build()
        WorkManager.getInstance(context).enqueue(work)
    }
}

class RoutineWorker(context: Context, params: WorkerParameters) : CoroutineWorker(context, params) {
    override suspend fun doWork(): Result {
        val app = applicationContext as Commonplace
        return try {
            // Keep catches up even when offline or notifications are off.
            app.library.status()
            val manager = app.getSystemService(NotificationManager::class.java) ?: return Result.success()
            if (!app.preferences.getBoolean(CHANNEL, false)) return Result.success()
            var pending = app.library.prompts()
            pending.firstOrNull { it.id == inputData.getString("prompt") }?.let {
                app.library.handlePrompt(it, inputData.getString("action") == "snooze")
                pending = app.library.prompts()
            }
            clearResolved(app, pending)
            manager.createNotificationChannel(NotificationChannel(CHANNEL, "Journal prompts", NotificationManager.IMPORTANCE_DEFAULT))
            if (Build.VERSION.SDK_INT >= 33 && app.checkSelfPermission(Manifest.permission.POST_NOTIFICATIONS)
                != PackageManager.PERMISSION_GRANTED) return Result.success()
            for (item in pending) manager.notify(TAG + item.id, ALERT, notification(app, item))
            Result.success()
        } catch (_: IllegalStateException) { Result.retry() }
    }
}
