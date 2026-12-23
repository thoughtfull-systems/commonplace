package systems.thoughtfull.commonplace

import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import android.graphics.Bitmap
import android.net.wifi.WifiManager
import android.os.PersistableBundle
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.compose.foundation.Image
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import com.google.zxing.BarcodeFormat
import com.google.zxing.qrcode.QRCodeWriter
import com.journeyapps.barcodescanner.ScanContract
import com.journeyapps.barcodescanner.ScanOptions

// Some Android devices filter the local-network advertisements iroh uses by default.
fun discoveryLock(context: Context): WifiManager.MulticastLock? {
    val wifi = context.applicationContext.getSystemService(WifiManager::class.java) ?: return null
    return wifi.createMulticastLock("Commonplace:discovery").apply {
        setReferenceCounted(false)
        acquire()
    }
}

@Composable
fun Spaces(library: Library, status: Status, invitation: String?, refresh: (Status) -> Unit, done: () -> Unit) {
    val action = rememberAction()
    var newName by rememberSaveable { mutableStateOf("") }
    var ticket by rememberSaveable { mutableStateOf(invitation.orEmpty()) }
    var invite by remember { mutableStateOf<Pair<String, String>?>(null) }
    var remove by remember { mutableStateOf<Pair<Space, Peer>?>(null) }
    var spaceToRename by rememberSaveable { mutableStateOf<String?>(null) }
    var deviceToRename by rememberSaveable { mutableStateOf<String?>(null) }
    var message by remember { mutableStateOf<String?>(null) }
    val scanner = rememberLauncherForActivityResult(ScanContract()) { result ->
        result.contents?.let { ticket = it.trim() }
    }
    val online = status.network == "ready"
    fun request(block: suspend () -> Unit) {
        message = null
        action {
            block()
            refresh(library.status())
        }
    }

    Heading("Spaces & sync") {
        TextButton(onClick = done) { Text("Done") }
    }
    ActionStatus(action)
    message?.let { Label(it, Modifier.padding(horizontal = 20.dp, vertical = 6.dp)) }
    Column(Modifier.fillMaxWidth().verticalScroll(rememberScrollState()).padding(horizontal = 18.dp),
        verticalArrangement = Arrangement.spacedBy(12.dp)) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            Column(Modifier.weight(1f)) {
                Text("This device · " + status.device.take(10))
                Label(if (online) "Ready for local sync" else status.network)
            }
            OutlinedButton(enabled = online && !action.busy, onClick = {
                request { library.call("sync"); message = "Sync requested" }
            }) { Text("Sync now") }
        }
        HorizontalDivider()
        Text("Join a space", style = MaterialTheme.typography.titleMedium)
        Text("Keep the inviting device on this network. Only join spaces from your own devices.",
            style = MaterialTheme.typography.bodySmall)
        OutlinedTextField(ticket, { ticket = it.trim() }, Modifier.fillMaxWidth(),
            label = { Text("Paste invite") }, maxLines = 3, readOnly = action.busy)
        Row(horizontalArrangement = Arrangement.spacedBy(12.dp)) {
            OutlinedButton(enabled = !action.busy, onClick = {
                scanner.launch(ScanOptions().setDesiredBarcodeFormats(ScanOptions.QR_CODE)
                    .setPrompt("Scan a Commonplace invite").setOrientationLocked(false).setBeepEnabled(false))
            }) { Text("Scan QR code") }
            Button(enabled = online && ticket.isNotBlank() && !action.busy, onClick = {
                request {
                    val space = library.call("join", "ticket" to ticket)
                    ticket = ""
                    message = "Joined " + space.getString("name")
                }
            }) { Text("Join") }
        }
        HorizontalDivider()
        Text("Your spaces", style = MaterialTheme.typography.titleMedium)
        status.spaces.forEach { space ->
            Surface(shape = RoundedCornerShape(16.dp), color = MaterialTheme.colorScheme.surfaceContainer,
                modifier = Modifier.fillMaxWidth()) {
                Column(Modifier.padding(14.dp)) {
                    Row(verticalAlignment = Alignment.CenterVertically) {
                        Text(space.name, Modifier.weight(1f), fontWeight = FontWeight.SemiBold)
                        TextButton(enabled = !action.busy, onClick = { spaceToRename = space.id }) { Text("Rename") }
                    }
                    Label(space.id.take(10))
                    Row(verticalAlignment = Alignment.CenterVertically) {
                        if (space.id == status.captureSpace) {
                            Label("Capture default", Modifier.weight(1f))
                        } else {
                            TextButton(enabled = !action.busy, onClick = {
                                request { library.call("default", "space" to space.id) }
                            }) { Text("Make default") }
                            Spacer(Modifier.weight(1f))
                        }
                        TextButton(enabled = online && !action.busy, onClick = {
                            request {
                                invite = space.name to library.call("invite", "space" to space.id).getString("ticket")
                            }
                        }) { Text("Invite") }
                    }
                    Row(verticalAlignment = Alignment.CenterVertically) {
                        Text("Files on this device", Modifier.weight(1f), style = MaterialTheme.typography.labelLarge)
                        Choice(if (space.attachmentMode == "full") "Full copy" else "On demand",
                            listOf("On demand", "Full copy")) { selection ->
                            val mode = if (selection == "Full copy") "full" else "on-demand"
                            if (mode != space.attachmentMode) request { library.attachmentMode(space.id, mode) }
                        }
                    }
                    Label(if (space.attachmentMode == "full") "Download every file when peers connect."
                        else "Download missing files when you open or share them.")
                    Label("${space.available} of ${space.total} files available offline", Modifier.padding(top = 6.dp))
                    if (space.unconfirmed > 0) Label(if (space.unconfirmed == 1)
                        "1 file has no confirmed backup on a full-copy peer."
                        else "${space.unconfirmed} files have no confirmed backup on a full-copy peer.")
                    Spacer(Modifier.height(8.dp))
                    if (space.peers.isEmpty()) Label("Only on this device")
                    space.peers.forEach { peer ->
                        HorizontalDivider()
                        Row(Modifier.padding(top = 8.dp), verticalAlignment = Alignment.CenterVertically) {
                            Column(Modifier.weight(1f)) {
                                Text(peer.displayName, style = MaterialTheme.typography.labelLarge)
                                if (peer.name != null) Label(peer.device.take(10))
                                Label(if (peer.synced == 0L) "Waiting for first sync" else timestamp(peer.synced))
                            }
                            TextButton(enabled = !action.busy, onClick = { deviceToRename = peer.device }) { Text("Rename") }
                            TextButton(enabled = !action.busy, onClick = { remove = space to peer }) { Text("Unpair") }
                        }
                        peer.attachmentMode?.let { mode ->
                            val policy = if (mode == "on-demand") "On demand" else "Full copy"
                            val state = policy + if (peer.attachmentsComplete) " · All files present" else " · Partial"
                            val time = if (peer.attachmentsSynced > 0) "  ·  " + timestamp(peer.attachmentsSynced) else ""
                            Label(state + time, Modifier.padding(bottom = 8.dp))
                        }
                        if (peer.error.isNotBlank()) Text(peer.error, style = MaterialTheme.typography.bodySmall,
                            color = MaterialTheme.colorScheme.error)
                    }
                }
            }
        }
        OutlinedTextField(newName, { newName = it }, Modifier.fillMaxWidth(),
            singleLine = true, label = { Text("New space name") })
        OutlinedButton(enabled = !action.busy && newName.isNotBlank(), onClick = {
            request {
                library.call("create_space", "name" to newName.trim())
                newName = ""
            }
        }) { Text("Create space") }
        Spacer(Modifier.height(12.dp))
    }

    status.spaces.find { it.id == spaceToRename }?.let { space ->
        RenameDialog("Rename space", space.name, done = { spaceToRename = null }) { name ->
            library.call("rename_space", "space" to space.id, "name" to name)
            refresh(library.status())
        }
    }
    status.spaces.asSequence().flatMap { it.peers.asSequence() }.find { it.device == deviceToRename }?.let { peer ->
        RenameDialog("Rename paired device", peer.name.orEmpty(), local = true, done = { deviceToRename = null }) { name ->
            library.call("rename_device", "device" to peer.device, "name" to name)
            refresh(library.status())
        }
    }
    invite?.let { (name, code) -> ShowInvite(name, code) { invite = null } }
    remove?.let { (space, peer) ->
        AlertDialog(
            onDismissRequest = { remove = null },
            title = { Text("Stop syncing " + space.name + "?") },
            text = { Text("Disconnect " + peer.displayName + " from this space. Existing copies stay on both devices.") },
            confirmButton = {
                TextButton(onClick = {
                    remove = null
                    request { library.call("unpair", "space" to space.id, "device" to peer.device) }
                }) { Text("Unpair") }
            },
            dismissButton = { TextButton(onClick = { remove = null }) { Text("Cancel") } },
        )
    }
}

@Composable
private fun RenameDialog(
    title: String, initial: String, local: Boolean = false, done: () -> Unit, save: suspend (String) -> Unit,
) {
    val action = rememberAction()
    var name by rememberSaveable { mutableStateOf(initial) }
    AlertDialog(
        onDismissRequest = { if (!action.busy) done() },
        title = { Text(title) },
        text = {
            Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                if (local) Label("This name is only shown on this device. Leave it blank to show the device ID.")
                OutlinedTextField(name, { name = it }, Modifier.fillMaxWidth(),
                    singleLine = true, label = { Text("Name") }, enabled = !action.busy)
                ActionStatus(action)
            }
        },
        confirmButton = {
            TextButton(enabled = !action.busy && (local || name.isNotBlank()), onClick = {
                action { save(name); done() }
            }) { Text("Save") }
        },
        dismissButton = { TextButton(enabled = !action.busy, onClick = done) { Text("Cancel") } },
    )
}

@Composable
private fun ShowInvite(space: String, ticket: String, done: () -> Unit) {
    val context = LocalContext.current
    val image = remember(ticket) {
        runCatching {
            val data = QRCodeWriter().encode(ticket, BarcodeFormat.QR_CODE, 650, 650)
            val pixels = IntArray(data.width * data.height) {
                if (data[it % data.width, it / data.width]) android.graphics.Color.BLACK else android.graphics.Color.WHITE
            }
            Bitmap.createBitmap(pixels, data.width, data.height, Bitmap.Config.ARGB_8888).asImageBitmap()
        }.getOrNull()
    }
    AlertDialog(
        onDismissRequest = done,
        title = { Text("Invite to $space") },
        text = {
            Column(Modifier.verticalScroll(rememberScrollState())) {
                image?.let { Image(it, "Space invite QR code", Modifier.fillMaxWidth().aspectRatio(1f)) }
                Text("One use within 10 minutes. Keep this app open and share only with your own device.")
            }
        },
        confirmButton = {
            TextButton(onClick = {
                val clip = ClipData.newPlainText("Private Commonplace invite", ticket)
                clip.description.extras = PersistableBundle().apply { putBoolean("android.content.extra.IS_SENSITIVE", true) }
                context.getSystemService(ClipboardManager::class.java)?.setPrimaryClip(clip)
                done()
            }) { Text("Copy invite") }
        },
        dismissButton = { TextButton(onClick = done) { Text("Done") } },
    )
}
