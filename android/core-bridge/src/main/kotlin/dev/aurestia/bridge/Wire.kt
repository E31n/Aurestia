package dev.aurestia.bridge

import kotlinx.serialization.*
import kotlinx.serialization.descriptors.*
import kotlinx.serialization.encoding.*
import kotlinx.serialization.json.*

val contractJson = Json { classDiscriminator = "kind" }

@JvmInline @Serializable value class Secret(val value: String) {
    override fun toString() = "Secret(***)"
}
@JvmInline @Serializable value class Private(val value: String) {
    override fun toString() = "Private(***)"
}

@Serializable
data class ArtResult(
    @SerialName("Ok") val ok: ArtPreview? = null,
    @SerialName("Err") val error: ArtProblem? = null,
) {
    init { require((ok == null) != (error == null)) }
}

internal abstract class Wire<T>(name: String) : KSerializer<T> {
    override val descriptor = buildClassSerialDescriptor(name)
    abstract fun Json.write(value: T): JsonElement
    abstract fun Json.read(element: JsonElement): T
    final override fun serialize(encoder: Encoder, value: T) = with(encoder as JsonEncoder) {
        encodeJsonElement(json.write(value))
    }
    final override fun deserialize(decoder: Decoder) = with(decoder as JsonDecoder) {
        json.read(decodeJsonElement())
    }
}

// Rust serializes each playlist and its sources as a two-element JSON array.
@Serializable(with = PlaylistSourceEntryWire::class)
data class PlaylistSourceEntry(val playlist: PlaylistId, val sources: List<SourceId>)

internal object PlaylistSourceEntryWire : Wire<PlaylistSourceEntry>("PlaylistSourceEntry") {
    override fun Json.write(value: PlaylistSourceEntry) = buildJsonArray {
        add(value.playlist)
        add(encodeToJsonElement(value.sources))
    }

    override fun Json.read(element: JsonElement) = element.jsonArray.run {
        require(size == 2)
        PlaylistSourceEntry(get(0).jsonPrimitive.long, decodeFromJsonElement<List<SourceId>>(get(1)))
    }
}

internal object PointWire : Wire<Point>("Point") {
    override fun Json.write(value: Point) = encodeToJsonElement(listOf(value.x, value.y))
    override fun Json.read(element: JsonElement) = element.jsonArray.run {
        require(size == 2)
        Point(get(0).jsonPrimitive.float, get(1).jsonPrimitive.float)
    }
}

internal object SizeWire : Wire<Size>("Size") {
    override fun Json.write(value: Size) = encodeToJsonElement(listOf(value.w, value.h))
    override fun Json.read(element: JsonElement) = element.jsonArray.run {
        require(size == 2)
        Size(get(0).jsonPrimitive.float, get(1).jsonPrimitive.float)
    }
}

internal object RectWire : Wire<Rect>("Rect") {
    override fun Json.write(value: Rect) = encodeToJsonElement(listOf(value.x, value.y, value.w, value.h))
    override fun Json.read(element: JsonElement) = element.jsonArray.run {
        require(size == 4)
        Rect(get(0).jsonPrimitive.float, get(1).jsonPrimitive.float, get(2).jsonPrimitive.float, get(3).jsonPrimitive.float)
    }
}

internal object PaintWire : Wire<Paint>("Paint") {
    override fun Json.write(value: Paint) = when (value) {
        is Paint.Solid -> JsonPrimitive(value.value)
        is Paint.Linear -> encodeToJsonElement(value)
    }
    override fun Json.read(element: JsonElement) = if (element is JsonPrimitive) Paint.Solid(element.content)
        else decodeFromJsonElement<Paint.Linear>(element)
}

internal object ColorWire : Wire<Color>("Color") {
    override fun Json.write(value: Color) = JsonPrimitive(when (value) {
        is Color.Token -> value.value
        is Color.Fixed -> value.value
    })
    override fun Json.read(element: JsonElement) = element.jsonPrimitive.content.let {
        if (it.startsWith("#")) Color.Fixed(it) else Color.Token(it)
    }
}

internal object AccentWire : Wire<Accent>("Accent") {
    override fun Json.write(value: Accent) = JsonPrimitive(when (value) {
        Accent.Auto -> "auto"
        Accent.Neutral -> "neutral"
        is Accent.Fixed -> value.color
    })
    override fun Json.read(element: JsonElement) = when (val s = element.jsonPrimitive.content) {
        "auto" -> Accent.Auto
        "neutral" -> Accent.Neutral
        else -> Accent.Fixed(s)
    }
}

internal object PermissionWire : Wire<Permission>("Permission") {
    override fun Json.write(value: Permission) = JsonPrimitive(when (value) {
        Permission.Storage -> "storage"
        is Permission.Net -> "net:" + value.host
        is Permission.Do -> "do:" + value.area
        is Permission.See -> value.topic
    })
    override fun Json.read(element: JsonElement) = element.jsonPrimitive.content.let {
        when {
            it == "storage" -> Permission.Storage
            it.startsWith("net:") -> Permission.Net(it.drop(4))
            it.startsWith("do:") -> Permission.Do(it.drop(3))
            else -> Permission.See(it)
        }
    }
}

internal object NodeWire : Wire<Node>("Node") {
    private val keys by lazy { Common.serializer().descriptor.elementNames.toSet() }
    override fun Json.write(value: Node) = JsonObject(
        encodeToJsonElement(value.block).jsonObject + encodeToJsonElement(value.common).jsonObject
    )
    override fun Json.read(element: JsonElement) = Node(
        decodeFromJsonElement(JsonObject(element.jsonObject - keys)),
        decodeFromJsonElement(JsonObject(element.jsonObject.filterKeys { it in keys })),
    )
}

internal object SettingFieldWire : Wire<SettingField>("SettingField") {
    override fun Json.write(value: SettingField) = buildJsonObject {
        put("key", value.key)
        put("label", value.label)
        put("default", value.default)
        encodeToJsonElement(value.kind).jsonObject.forEach { (k, v) -> put(k, v) }
    }
    override fun Json.read(element: JsonElement) = element.jsonObject.run {
        SettingField(
            getValue("key").jsonPrimitive.content, getValue("label").jsonPrimitive.content,
            decodeFromJsonElement(JsonObject(this - setOf("key", "label", "default"))),
            get("default") ?: JsonNull,
        )
    }
}

internal object ActionWire : Wire<Action>("Action") {
    private val empty = JsonObject(emptyMap())
    override fun Json.write(value: Action) = buildJsonObject {
        put("name", value.name)
        if (value.args != empty) put("args", value.args)
        value.grants?.let { put("grants", encodeToJsonElement(it)) }
    }
    override fun Json.read(element: JsonElement): Action {
        if (element is JsonPrimitive) return Action(element.content)
        val fields = element.jsonObject
        require(fields.keys.all { it == "name" || it == "args" || it == "grants" })
        return Action(
            fields.getValue("name").jsonPrimitive.content,
            fields["args"]?.takeUnless { it is JsonNull } ?: empty,
            fields["grants"]?.let { decodeFromJsonElement<List<Permission>?>(it) },
        )
    }
}
