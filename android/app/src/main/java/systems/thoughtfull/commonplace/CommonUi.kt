package systems.thoughtfull.commonplace

import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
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
    primaryContainer = Color(0xFFE9EDF4), onPrimaryContainer = Color(0xFF222630),
    secondary = Color(0xFF4B5A72), onSecondary = Color.White,
    secondaryContainer = Color(0xFFE1E7F2), onSecondaryContainer = Color(0xFF202D45),
    background = Color(0xFFFAF9F6), onBackground = Color(0xFF222630),
    surface = Color(0xFFFAF9F6), onSurface = Color(0xFF222630),
    surfaceContainer = Color(0xFFF0EEEA), surfaceContainerLowest = Color(0xFFFFFEFB),
    surfaceVariant = Color(0xFFF5F3EF), onSurfaceVariant = Color(0xFF5E6269),
    outlineVariant = Color(0xFFDEDBD4), error = Color(0xFF893420), errorContainer = Color(0xFFF4E8E2),
)
private val dark = darkColorScheme(
    primary = Color(0xFFEDAF6D), onPrimary = Color(0xFF331E0B),
    primaryContainer = Color(0xFF3D3328), onPrimaryContainer = Color(0xFFF6F0E9),
    secondary = Color(0xFFF1BF87), onSecondary = Color(0xFF331E0B),
    secondaryContainer = Color(0xFF53381E), onSecondaryContainer = Color(0xFFFFDDB4),
    background = Color(0xFF242321), onBackground = Color(0xFFF6F0E9),
    surface = Color(0xFF242321), onSurface = Color(0xFFF6F0E9),
    surfaceContainer = Color(0xFF2C2A28), surfaceContainerLowest = Color(0xFF302E2B),
    surfaceVariant = Color(0xFF282725), onSurfaceVariant = Color(0xFFC2BBB2),
    outlineVariant = Color(0xFF47433E), error = Color(0xFFFFB59C), errorContainer = Color(0xFF44312B),
)

@Composable
fun ClassicChrome(content: @Composable RowScope.() -> Unit) {
    Column(Modifier.fillMaxWidth().background(MaterialTheme.colorScheme.surfaceContainer)) {
        Row(Modifier.fillMaxWidth().heightIn(min = 54.dp).padding(horizontal = 12.dp),
            verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp),
            content = content)
        HorizontalDivider(color = MaterialTheme.colorScheme.outlineVariant)
    }
}

@Composable
fun WorkspaceTitle(title: String, modifier: Modifier = Modifier) {
    Text(title, modifier, style = MaterialTheme.typography.headlineMedium, fontWeight = FontWeight.Bold,
        maxLines = 1, overflow = TextOverflow.Ellipsis)
}

@Composable
fun ClassicButton(
    label: String, filled: Boolean = false, icon: Int? = null, enabled: Boolean = true, onClick: () -> Unit,
) {
    val theme = MaterialTheme.colorScheme
    OutlinedButton(onClick, enabled = enabled, shape = RoundedCornerShape(8.dp),
        colors = ButtonDefaults.outlinedButtonColors(
            containerColor = if (filled) theme.primary else theme.surfaceContainerLowest,
            contentColor = if (filled) theme.onPrimary else theme.onSurface,
        ),
        border = BorderStroke(1.dp, if (filled && enabled) theme.primary else theme.outlineVariant),
        contentPadding = PaddingValues(horizontal = 11.dp, vertical = 5.dp)) {
        icon?.let {
            Icon(painterResource(it), null, Modifier.size(16.dp))
            Spacer(Modifier.width(5.dp))
        }
        Text(label, maxLines = 1)
    }
}

@Composable
fun ClassicSegment(options: List<String>, current: String, select: (String) -> Unit) {
    val colors = MaterialTheme.colorScheme
    Row(Modifier.clip(RoundedCornerShape(9.dp)).background(colors.surfaceContainer).padding(horizontal = 3.dp)) {
        for (option in options) {
            val shape = RoundedCornerShape(7.dp)
            Box(Modifier.heightIn(min = 44.dp).clip(shape)
                .selectable(option == current, role = Role.Tab, onClick = { select(option) }),
                contentAlignment = Alignment.Center) {
                Text(option, Modifier.clip(shape)
                    .background(if (option == current) colors.surfaceContainerLowest else Color.Transparent)
                    .padding(horizontal = 11.dp, vertical = 5.dp), style = MaterialTheme.typography.labelLarge,
                    color = if (option == current) colors.onSurface else colors.onSurfaceVariant)
            }
        }
    }
}

@Composable
fun Modifier.classicPanel(first: Boolean = true, last: Boolean = true): Modifier {
    val colors = MaterialTheme.colorScheme
    val start = if (first) 11.dp else 0.dp
    val end = if (last) 11.dp else 0.dp
    val shape = RoundedCornerShape(topStart = start, topEnd = start, bottomStart = end, bottomEnd = end)
    return clip(shape).background(colors.surfaceContainerLowest).border(1.dp, colors.outlineVariant, shape)
}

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
