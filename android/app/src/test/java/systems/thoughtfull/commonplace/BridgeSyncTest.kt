package systems.thoughtfull.commonplace

import java.io.File
import java.util.concurrent.TimeUnit
import kotlinx.coroutines.delay
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import org.json.JSONObject
import org.junit.Assert.*
import org.junit.Assume.assumeTrue
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder

/**
 * Optional cross-client smoke test. The Android repository talks to the real generated
 * UniFFI bridge on the host, with two temporary libraries. No attached phone is used.
 */
class BridgeSyncTest {
    @get:Rule val data = TemporaryFolder()

    @Test fun disconnectedCaptureAndLinuxEdit() = runBlocking {
        val program = System.getenv("COMMONPLACE_TEST_CLI").orEmpty()
        assumeTrue("Set COMMONPLACE_TEST_CLI to enable the Linux peer test", program.isNotEmpty())
        val directory = data.newFolder("linux")
        fun command(vararg args: String) = ProcessBuilder(program, *args)
            .apply {
                environment()["COMMONPLACE_HOME"] = directory.absolutePath
                environment().remove("COMMONPLACE_PORT")
                environment().remove("DISPLAY")
                environment().remove("WAYLAND_DISPLAY")
            }
        fun cli(vararg args: String): JSONObject {
            val process = command("--json", *args).redirectErrorStream(true).start()
            val result = process.inputStream.bufferedReader().readText()
            check(process.waitFor() == 0) { result }
            return JSONObject(result)
        }
        suspend fun await(predicate: suspend () -> Boolean) {
            withTimeout(45_000) {
                while (!predicate()) delay(200)
            }
        }
        suspend fun serve(block: suspend () -> Unit) {
            val instance = command("serve").inheritIO().start()
            try {
                await {
                    check(instance.isAlive) { "Linux server exited during startup" }
                    File(directory, "instance.sock").exists()
                }
                await { cli("status").optString("network") == "ready" }
                block()
            } finally {
                // Shut down cleanly so the socket disappears before a subsequent start.
                runCatching { cli("stop") }
                if (!instance.waitFor(5, TimeUnit.SECONDS)) instance.destroyForcibly().waitFor()
            }
        }
        Library(data.newFolder("android")).use { phone ->
            await { phone.status().network == "ready" }
            serve {
                val ticket = cli("invite").getString("ticket")
                val joined = phone.call("join", "ticket" to ticket)
                assertEquals(joined.getString("id"), phone.status().captureSpace)
            }
            val memo = phone.capture("Offline capture ↑")
            assertTrue(memo.inbox)
            serve {
                cli("sync")
                phone.call("sync")
                await { cli("inbox").getJSONArray("notes").optJSONObject(0)?.getString("id") == memo.id }
                val change = "Linux CLI edit ↓"
                val edited = cli("edit", memo.id, "--expected", memo.version, change)
                await { phone.get(memo.id).version == edited.getString("version") }
                assertEquals(change, phone.get(memo.id).body)
            }
        }
    }
}
