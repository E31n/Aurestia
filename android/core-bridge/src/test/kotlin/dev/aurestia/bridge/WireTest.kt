package dev.aurestia.bridge

import java.io.File
import kotlinx.serialization.KSerializer
import kotlinx.serialization.json.*
import org.junit.Assert.assertEquals
import org.junit.Test

class WireTest {
    @Test fun every_contract_type_crosses() {
        val seen = mutableSetOf<String>()
        File(System.getProperty("contracts.golden")!!).listFiles()!!.filter { it.extension == "json" }.forEach { file ->
            contractJson.parseToJsonElement(file.readText()).jsonObject.forEach { (name, cases) ->
                seen.add(name)
                for (sample in cases.jsonArray) roundTrip(name, samples.getValue(name), sample)
            }
        }
        assertEquals(samples.keys, seen)
    }

    private fun <T> roundTrip(name: String, codec: KSerializer<T>, sample: JsonElement) {
        val value = contractJson.decodeFromJsonElement(codec, sample)
        assertEquals(name, sample, contractJson.encodeToJsonElement(codec, value))
    }
}
