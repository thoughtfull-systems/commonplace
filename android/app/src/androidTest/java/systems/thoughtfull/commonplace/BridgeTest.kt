package systems.thoughtfull.commonplace

import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import java.io.File
import org.json.JSONObject
import org.junit.Assert.*
import org.junit.Test
import org.junit.runner.RunWith
import systems.thoughtfull.commonplace.core.Mobile

@RunWith(AndroidJUnit4::class)
class BridgeTest {
    @Test fun nativeCaptureSurvivesReopening() {
        val cache = InstrumentationRegistry.getInstrumentation().targetContext.cacheDir
        val root = File(cache, "test-" + java.util.UUID.randomUUID())
        val id = Mobile(root.path).use {
            JSONObject(it.request("""{"op":"capture","body":"From Android 🚲"}""")).getString("id")
        }
        Mobile(root.path).use {
            val memo = JSONObject(it.request("""{"op":"get","id":"$id"}"""))
            assertTrue(memo.getBoolean("inbox"))
            assertEquals("From Android 🚲", memo.getString("body"))
        }
    }
}
