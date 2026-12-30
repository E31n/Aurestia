package dev.aurestia.feature.settings

import dev.aurestia.bridge.*
import dev.aurestia.testing.FakeCore
import kotlin.coroutines.Continuation
import kotlin.coroutines.resume
import kotlin.coroutines.suspendCoroutine
import kotlinx.coroutines.test.runTest
import kotlinx.coroutines.yield
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonPrimitive
import org.junit.Assert.*
import org.junit.Test

class PluginBrowserTest {
    private val core = FakeCore()
    private val key = SettingKey.Ui("plugins.repositories")

    private fun emptyCatalog(repo: String) = QueryResult.PluginCatalog(
        PluginCatalog(repository = repo, version = "v1", digest = "digest", plugins = emptyList()),
    )

    @Test fun accepts_only_github_repositories_and_reads_canonical_unique_history() {
        assertEquals("Studio/Mixes", pluginRepository(" https://GitHub.com/Studio/Mixes.git/ "))
        assertEquals("Studio/Mixes", pluginRepository("Studio/Mixes"))
        for (bad in listOf("https://other.example/a/b", "https://github.com/a/b/releases", "a/..",
            "a/b?token=x", "a/b#ref", "bad name/repo", "https://user@github.com/a/b", "a/")) {
            assertNull(bad, pluginRepository(bad))
        }
        val history = JsonArray(listOf(JsonPrimitive("Studio/Mixes"), JsonPrimitive("studio/mixes"),
            JsonPrimitive(42), JsonPrimitive("invalid"), JsonPrimitive("a/b")))
        assertEquals(listOf("Studio/Mixes", "a/b"), pluginRepositories(history))
        assertTrue(pluginRepositories(JsonPrimitive("a/b")).isEmpty())
    }

    @Test fun saved_repositories_are_passive_and_forgetting_cancels_a_refresh_without_uninstalling() = runTest {
        val repo = "Studio/Mixes"
        val other = JsonPrimitive("a/b")
        core.settings.value = SettingsSlice(mapOf(key to JsonArray(listOf(other, JsonPrimitive(repo)))), emptyList())
        lateinit var reply: Continuation<QueryResult>
        val requests = mutableListOf<Query>()
        core.answer = { query ->
            requests += query
            suspendCoroutine { reply = it }
        }
        val browser = PluginBrowser(core, this)
        browser.edit(repo)
        yield()
        assertTrue(requests.isEmpty())
        browser.browse()
        yield()
        assertTrue(browser.loading)
        assertEquals(listOf(Query.PluginCatalog(repo)), requests)
        browser.forget(repo)
        reply.resume(emptyCatalog(repo))
        yield()
        assertFalse(browser.loading)
        assertNull(browser.catalog)
        assertEquals(listOf(Intent.Settings(SettingsIntent.Set(key, JsonArray(listOf(other))))), core.intents)
    }

    @Test fun late_reply_cannot_replace_new_results_or_save_the_wrong_repository() = runTest {
        lateinit var reply: Continuation<QueryResult>
        core.answer = { request ->
            if (request == Query.PluginCatalog("first/repo")) suspendCoroutine { reply = it }
            else emptyCatalog("second/repo")
        }
        val browser = PluginBrowser(core, this)
        browser.browse("first/repo")
        yield()
        browser.browse("https://github.com/second/repo/")
        yield()
        reply.resume(emptyCatalog("first/repo"))
        yield()
        assertEquals("second/repo", browser.catalog?.repository)
        assertTrue(browser.catalog!!.plugins.isEmpty())
        val saved = JsonArray(listOf(JsonPrimitive("second/repo")))
        assertEquals(listOf(Intent.Settings(SettingsIntent.Set(key, saved))), core.intents)
        browser.edit("third/repo")
        assertNull(browser.catalog)
    }

    @Test fun failure_and_mismatched_reply_allow_explicit_retry_only() = runTest {
        val browser = PluginBrowser(core, this)
        var attempts = 0
        core.answer = {
            when (++attempts) {
                1 -> error("offline")
                2 -> emptyCatalog("other/repo")
                else -> emptyCatalog("a/b")
            }
        }
        repeat(2) {
            browser.browse("a/b")
            yield()
            assertTrue(browser.failed)
            assertFalse(browser.loading)
            assertNull(browser.catalog)
            assertTrue(core.intents.isEmpty())
        }
        browser.browse()
        yield()
        assertFalse(browser.failed)
        assertEquals("a/b", browser.catalog?.repository)
        assertEquals(3, attempts)
    }

    @Test fun a_review_from_before_refresh_cannot_install_even_the_same_id() = runTest {
        val browser = PluginBrowser(core, this)
        val plugin = CatalogPlugin(
            id = "mix", title = "Mix", version = "1", description = "", author = "Studio",
            asset = "mix.zip", sha256 = "asset", hosts = emptyList(),
        )
        val catalog = PluginCatalog(repository = "a/b", version = "v1", digest = "first", plugins = listOf(plugin))
        core.answer = { QueryResult.PluginCatalog(catalog) }
        browser.browse("a/b")
        yield()
        assertEquals(catalog, browser.catalog)
        core.answer = { QueryResult.PluginCatalog(catalog.copy(digest = "second")) }
        browser.browse()
        yield()
        assertEquals("second", browser.catalog?.digest)
        browser.install(catalog, plugin)
        assertTrue(core.intents.none { it is Intent.Source })
    }
}
