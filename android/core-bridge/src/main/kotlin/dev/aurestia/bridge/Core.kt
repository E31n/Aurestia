package dev.aurestia.bridge

import android.content.Context
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.atomic.AtomicBoolean
import java.util.concurrent.atomic.AtomicLong
import kotlinx.coroutines.*
import kotlinx.coroutines.flow.*
import kotlinx.serialization.encodeToString
import uniffi.au_ffi.BridgeException
import uniffi.au_ffi.openCore

internal object Verifier {
    init { System.loadLibrary("au_ffi") }
    @JvmStatic external fun initialize(context: Context)
}

class CoreException(val error: CoreError) : Exception(error.message) {
    val code get() = error.code
}

private inline fun <T> crossing(block: () -> T): T = try {
    block()
} catch (error: BridgeException.Core) {
    throw CoreException(contractJson.decodeFromString(error.json))
}

/** Only the application reads the native queue. Collectors can disappear without consuming anything. */
internal class Inbox<T>(private val ids: AtomicLong) {
    private val pending = MutableStateFlow(emptyList<Waiting<T>>())
    val items = pending.asStateFlow()

    suspend fun collect(next: suspend () -> T) {
        while (currentCoroutineContext().isActive) {
            pending.first { it.size < 16 }
            val entry = Waiting(ids.incrementAndGet(), next())
            pending.update { it + entry }
        }
    }

    fun done(id: Long) = pending.update { it.filterNot { entry -> entry.id == id } }
}

class Core(context: Context, audio: AudioBackend, private val platform: Platform) : CoreClient, AutoCloseable {
    private val closed = AtomicBoolean()
    private val owner = SupervisorJob()
    private val scope = CoroutineScope(owner + Dispatchers.Default)
    private val player = SpeakerAdapter(audio)
    private val native = runBlocking(Dispatchers.IO) {
        Verifier.initialize(context.applicationContext)
        crossing { openCore(platform, player, platform.network(), platform.battery()) }
    }

    private inline fun <reified T> observe(topic: String, instance: String? = null): StateFlow<T> {
        val sub = crossing { native.subscribe(topic, instance) }
        val state = MutableStateFlow(contractJson.decodeFromString<T>(sub.initial()))
        scope.launch {
            while (isActive) {
                val json = crossing { sub.changed() } ?: break
                state.value = contractJson.decodeFromString<T>(json)
            }
        }.invokeOnCompletion { sub.close() }
        return state.asStateFlow()
    }

    override val playback = observe<PlaybackSlice>("playback")
    override val queue = observe<QueueSlice>("queue")
    override val library = observe<LibrarySlice>("library")
    override val sources = observe<SourcesSlice>("sources")
    override val lyrics = observe<LyricsSlice>("lyrics")
    override val theme = observe<ThemeSlice>("theme")
    override val home = observe<HomeSlice>("home")
    override val widgets = observe<WidgetsSlice>("widgets")
    override val downloads = observe<DownloadsSlice>("downloads")
    override val settings = observe<SettingsSlice>("settings")
    override val connect = observe<ConnectSlice>("connect")
    override val sound = observe<SoundSlice>("sound")
    override val system = observe<SystemSlice>("system")
    private val frames = ConcurrentHashMap<String, StateFlow<WidgetFrame>>()

    // Read the first frame synchronously, then hold a native cursor only while this tile is visible.
    override fun frame(instance: String) = frames.computeIfAbsent(instance) {
        val initial = native.subscribe("frame", instance).use {
            contractJson.decodeFromString<WidgetFrame>(it.initial())
        }
        flow {
            native.subscribe("frame", instance).use { sub ->
                emit(contractJson.decodeFromString<WidgetFrame>(sub.initial()))
                while (true) {
                    val json = sub.changed() ?: break
                    emit(contractJson.decodeFromString<WidgetFrame>(json))
                }
            }
        }.stateIn(scope, SharingStarted.WhileSubscribed(5000), initial)
    }

    private val ids = AtomicLong()
    private val messages = Inbox<Notice>(ids)
    private val actions = Inbox<UiRequest>(ids)
    override val notices = messages.items
    override val requests = actions.items
    init {
        scope.launch { messages.collect { contractJson.decodeFromString<Notice>(crossing { native.nextNotice() }) } }
        scope.launch { actions.collect { contractJson.decodeFromString<UiRequest>(crossing { native.nextRequest() }) } }
        platform.listen { network, battery ->
            if (!closed.get()) native.deviceState(network, battery)
        }
    }

    override fun done(what: Waiting<*>) {
        messages.done(what.id)
        actions.done(what.id)
    }

    override fun dispatch(intent: Intent) = crossing { native.dispatch(contractJson.encodeToString(intent)) }
    override fun monoMs() = native.monoMs()
    internal fun sequence() = native.nextSeekSequence()

    override suspend fun query(q: Query): QueryResult = withContext(Dispatchers.Default) {
        contractJson.decodeFromString<QueryResult>(crossing { native.query(contractJson.encodeToString(q)) })
    }

    override fun close() {
        if (!closed.compareAndSet(false, true)) return
        platform.close()
        try {
            runBlocking(Dispatchers.IO) {
                owner.cancelAndJoin()
                crossing { native.shutdown() }
            }
        } finally {
            player.close()
            native.close()
        }
    }
}
