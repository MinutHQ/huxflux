import java.nio.file.Files
import java.nio.file.Path
import kotlin.system.exitProcess
import kotlinx.coroutines.async
import kotlinx.coroutines.cancelAndJoin
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.delay
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import uniffi.huxflux.*

// What an Android app does, with the real example hub. `check.sh` starts it.

/** In place of Android's keystore. */
class Memory : KeyStore {
    @Volatile var secret: ByteArray? = null
    @Volatile var isBroken = false

    override fun read(): ByteArray? = if (isBroken) throw IllegalStateException("a mistake in the app") else secret

    override fun save(secret: ByteArray) {
        this.secret = secret
    }
}

fun environment(name: String) = checkNotNull(System.getenv(name)) { "$name is missing" }

suspend fun codeOf(work: suspend () -> Unit): String =
    try {
        work()
        "nothing failed"
    } catch (problem: HubProblem.Failed) {
        problem.code
    }

suspend fun Following.until(text: String): Int {
    val texts = mutableMapOf<String, String>()
    var updates = 0
    while (true) {
        updates++
        val seen =
            when (val update = next()) {
                is Update.Whole -> update.json
                is Update.Changed -> {
                    update.texts.forEach { texts.merge(it.id, it.text, String::plus) }
                    update.items.joinToString() + texts.values.joinToString()
                }
                is Update.Refused -> error(update.text)
            }
        if (seen.contains(text)) return updates
    }
}

suspend fun Sdk.pairAndConnect(): Hub {
    val hub = pair(environment("LINK"))
    hub.states().use { states -> while (states.next() != HubState.Connected(throughRelay = true)) {} }
    return hub
}

suspend fun check(folder: Path) = coroutineScope {
    val keys = Memory()
    // Nothing of it may be left when the folder is opened again below.
    val sdk = openSdk(folder.toString(), "Kotlin", keys)
    val hub = sdk.pairAndConnect()
    println("It is paired, and connected through the relay.")

    val words = "Größer als der Mond 🥾"
    val message = """{"text": "steps\ntell $words"}"""
    val chat = """{"harness": "scripted", "machine": "${environment("MACHINE")}", "message": $message}"""
    val made = hub.outcome(hub.send("POST", "/v1/agents", chat))
    val id = checkNotNull(Regex("agt_\\w+").find(made)) { made }.value
    val path = "/v1/agents/$id/transcript"
    val following = hub.follow(path, emptyList())
    println("It followed the chat with ${following.until("""text":"$words""")} updates.")

    // A screen that is closed while it waits.
    val waiting = async { following.next() }
    delay(200)
    waiting.cancelAndJoin()
    hub.outcome(hub.send("POST", "/v1/agents/$id/messages", """{"text": "steps\ntell Still here."}"""))
    following.until("Still here.")
    check(!following.loadOlder())
    println("It goes on after waiting was cancelled.")

    check("\"data\":[" in hub.get("/v1/crashes"))
    check("Huxflux" in hub.get("/v1/diagnostics"))
    println("Crash reports and the file about problems can be read.")

    check(codeOf { hub.get("/v1/agents/agt_nobody") } != "nothing failed")
    check(codeOf { hub.outcome("unknown") } == "command_not_found")
    check(codeOf { hub.sendUnsaved("POST", "/v1/secret-requests/req_nobody/answer", "{}") } != "nothing failed")
    check(codeOf { openSdk(folder.toString(), "Kotlin", keys) } == "already_open")
    check(codeOf { openNotification(keys, "AAAA") } == "unreadable")
    val broken = Memory().apply { isBroken = true }
    check(codeOf { openSdk("$folder/broken", "Kotlin", broken) } == "keys_unavailable")
    check(hub.commands().isEmpty())
    println("Errors are values, also those of the app.")

    val editing = hub.edit("art_nobody")
    editing.hear("""{"type": "connect", "query": {}}""")
    check("\"offline\"" in editing.next())
    check(hub.unsentEdits().isEmpty())
    println("An editor hears from the hub.")

    val file = Files.write(folder.resolve("sent"), ByteArray(3_000_000) { it.toByte() })
    val upload = hub.upload(file.toString())
    check(upload.finish().length == 64 && upload.done() == 3_000_000UL)
    println("A file arrived.")

    val workspace = checkNotNull(Regex("wsp_\\w+").find(hub.get("/v1/agents/$id"))).value
    hub.localhost(workspace, null).use { localhost ->
        while (localhost.next().status != LocalhostStatus.On) {}
        localhost.choose(listOf(9u.toUShort()))
        while (localhost.next().ports.none { it.port == 9u.toUShort() && it.state == PortState.Waiting }) {}
    }
    println("It used a workspace as localhost.")

    sdk.setActive(false)
    delay(300)
    // The editor is still there, as a screen can be.
    sdk.end()
    val again = openSdk(folder.toString(), "Kotlin", keys)
    val begun = System.nanoTime()
    again.hubs().single().follow(path, emptyList()).until("Still here.")
    println("It opened again after ${(System.nanoTime() - begun) / 1_000_000} ms.")
    again.remove(again.hubs().single().id())
    check(again.hubs().isEmpty())
    listOf(editing, upload, following, hub, sdk).forEach { (it as AutoCloseable).close() }
}

fun main() {
    val folder = Files.createTempDirectory("huxflux-kotlin")
    try {
        runBlocking { withTimeout(60_000) { check(folder) } }
    } finally {
        folder.toFile().deleteRecursively()
    }
    println("Everything works.")
    exitProcess(0)
}
