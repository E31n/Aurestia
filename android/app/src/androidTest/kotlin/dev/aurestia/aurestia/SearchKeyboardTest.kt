package dev.aurestia.aurestia

import android.graphics.Rect
import android.os.SystemClock
import android.view.WindowInsets
import android.view.accessibility.AccessibilityNodeInfo
import androidx.test.core.app.ActivityScenario
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.filters.SdkSuppress
import androidx.test.platform.app.InstrumentationRegistry
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith

/** Run on a phone emulator with a software keyboard enabled. Uses the real IME and app shell. */
@RunWith(AndroidJUnit4::class)
@SdkSuppress(minSdkVersion = 30)
class SearchKeyboardTest {
    private val instrumentation = InstrumentationRegistry.getInstrumentation()

    private fun AccessibilityNodeInfo.findNode(match: (AccessibilityNodeInfo) -> Boolean): AccessibilityNodeInfo? {
        if (match(this)) return this
        for (index in 0 until childCount) getChild(index)?.findNode(match)?.let { return it }
        return null
    }

    private fun awaitNode(label: String, match: (AccessibilityNodeInfo) -> Boolean): AccessibilityNodeInfo {
        val deadline = SystemClock.elapsedRealtime() + 20_000
        while (SystemClock.elapsedRealtime() < deadline) {
            instrumentation.uiAutomation.rootInActiveWindow?.findNode(match)?.let { return it }
            SystemClock.sleep(100)
        }
        val root = instrumentation.uiAutomation.rootInActiveWindow
        val nodes = mutableListOf<String>()
        root?.findNode {
            if (nodes.size < 40) nodes.add("${it.className} clickable=${it.isClickable} editable=${it.isEditable} text=${!it.text.isNullOrEmpty()}")
            false
        }
        error("Could not find $label in ${root?.packageName}, nodes $nodes")
    }

    @Test fun queryRemainsVisibleWithKeyboardOpen() {
        ActivityScenario.launch(MainActivity::class.java).use { screen ->
            val label = instrumentation.targetContext.getString(R.string.shell_nav_search)
            var search = awaitNode("Search tab") { it.text?.toString() == label || it.contentDescription?.toString() == label }
            while (!search.isClickable) search = checkNotNull(search.parent)
            assertTrue(search.performAction(AccessibilityNodeInfo.ACTION_CLICK))
            awaitNode("focused search field") { it.isEditable && it.isFocused }
            val deadline = SystemClock.elapsedRealtime() + 5_000
            var keyboardTop = 0
            while (keyboardTop == 0 && SystemClock.elapsedRealtime() < deadline) {
                SystemClock.sleep(100)
                screen.onActivity {
                    val decor = it.window.decorView
                    val inset = decor.rootWindowInsets.getInsets(WindowInsets.Type.ime()).bottom
                    if (inset > 0) keyboardTop = decor.height - inset
                }
            }
            assertTrue("Enable the on-screen keyboard on this emulator", keyboardTop > 0)
            instrumentation.sendStringSync("night sky")
            val field = awaitNode("entered query") { it.isEditable && it.text?.contains("night sky") == true }
            val bounds = Rect().also { field.getBoundsInScreen(it) }
            assertTrue(field.isVisibleToUser && bounds.height() > 0 && bounds.bottom <= keyboardTop)
        }
    }
}
