package systems.thoughtfull.commonplace

import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import java.time.Instant
import java.time.ZoneId
import java.time.format.DateTimeFormatter
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.launch

private val light = lightColorScheme(
    primary = Color(0xFF2D3C58), onPrimary = Color.White,
    primaryContainer = Color(0xFFE1E7F2), onPrimaryContainer = Color(0xFF202D45),
    secondary = Color(0xFF4B5A72), onSecondary = Color.White,
    secondaryContainer = Color(0xFFE1E7F2), onSecondaryContainer = Color(0xFF202D45),
    background = Color(0xFFFAF9F6), onBackground = Color(0xFF222222),
    surface = Color(0xFFFAF9F6), onSurface = Color(0xFF222222),
    surfaceContainer = Color(0xFFF0EFEA), surfaceContainerLowest = Color.White,
    onSurfaceVariant = Color(0xFF575958), outlineVariant = Color(0xFFDBDAD5),
)
private val dark = darkColorScheme(
    primary = Color(0xFFEDAF6D), onPrimary = Color(0xFF331E0B),
    primaryContainer = Color(0xFF53381E), onPrimaryContainer = Color(0xFFFFDDB4),
    secondary = Color(0xFFF1BF87), onSecondary = Color(0xFF331E0B),
    secondaryContainer = Color(0xFF53381E), onSecondaryContainer = Color(0xFFFFDDB4),
    background = Color(0xFF181817), onBackground = Color(0xFFF0EFEC),
    surface = Color(0xFF181817), onSurface = Color(0xFFF0EFEC),
    surfaceContainer = Color(0xFF252524), surfaceContainerLowest = Color(0xFF222221),
    onSurfaceVariant = Color(0xFFC4C3BF), outlineVariant = Color(0xFF424240),
)

@Composable
fun Page(content: @Composable ColumnScope.() -> Unit) {
    MaterialTheme(colorScheme = if (isSystemInDarkTheme()) dark else light) {
        Surface(Modifier.fillMaxSize()) {
            Box(Modifier.safeDrawingPadding().imePadding(), contentAlignment = Alignment.TopCenter) {
                Column(Modifier.widthIn(max = 720.dp).fillMaxSize(), content = content)
            }
        }
    }
}

@Composable
fun Heading(title: String, actions: @Composable RowScope.() -> Unit = {}) {
    Row(
        Modifier.fillMaxWidth().padding(horizontal = 18.dp, vertical = 8.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Text(title, Modifier.weight(1f), fontFamily = FontFamily.Serif, fontSize = 27.sp,
            maxLines = 1, overflow = TextOverflow.Ellipsis)
        actions()
    }
}

@Composable
fun Label(label: String, modifier: Modifier = Modifier) {
    Text(label, modifier, color = MaterialTheme.colorScheme.onSurfaceVariant,
        style = MaterialTheme.typography.labelMedium)
}

@Composable
fun CaptureButton(action: () -> Unit) {
    Button(onClick = action, shape = RoundedCornerShape(14.dp),
        contentPadding = PaddingValues(horizontal = 14.dp, vertical = 10.dp)) {
        Icon(painterResource(R.drawable.ic_add), null, Modifier.size(18.dp))
        Spacer(Modifier.width(6.dp))
        Text("Capture")
    }
}

fun timestamp(millis: Long): String = Instant.ofEpochMilli(millis)
    .atZone(ZoneId.systemDefault()).format(DateTimeFormatter.ofPattern("MMM d, yyyy · HH:mm"))

@Composable
fun Failure(message: String, dismiss: () -> Unit) {
    Surface(color = MaterialTheme.colorScheme.errorContainer, shape = RoundedCornerShape(12.dp),
        modifier = Modifier.padding(horizontal = 14.dp)) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            Text(message, Modifier.weight(1f).padding(12.dp), style = MaterialTheme.typography.bodySmall)
            TextButton(onClick = dismiss) { Text("Dismiss") }
        }
    }
}

// Launch one UI action at a time. Failures keep the current form/draft available.
class Action(private val scope: kotlinx.coroutines.CoroutineScope) {
    var busy by mutableStateOf(false)
        private set
    var error by mutableStateOf<String?>(null)

    operator fun invoke(block: suspend () -> Unit) {
        if (busy) return
        error = null
        busy = true
        scope.launch {
            try {
                block()
            } catch (e: CancellationException) {
                throw e
            } catch (e: Exception) {
                error = e.message ?: "Unable to complete this action"
            } finally {
                busy = false
            }
        }
    }
}

@Composable
fun rememberAction(): Action {
    val scope = rememberCoroutineScope()
    return remember(scope) { Action(scope) }
}

@Composable
fun ActionStatus(action: Action) {
    if (action.busy) LinearProgressIndicator(Modifier.fillMaxWidth())
    action.error?.let { Failure(it) { action.error = null } }
}
