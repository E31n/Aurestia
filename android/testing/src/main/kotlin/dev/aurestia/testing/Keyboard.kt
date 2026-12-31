package dev.aurestia.testing

import android.view.View
import android.view.ViewTreeObserver

/** Robolectric dispatches test keystrokes without the framework's touch-mode change.
 * Deliver that change to the window so Compose buttons can receive keyboard focus. */
fun View.enterKeyboardMode() {
    ViewTreeObserver::class.java.getDeclaredMethod("dispatchOnTouchModeChanged", Boolean::class.javaPrimitiveType)
        .apply { isAccessible = true }
        .invoke(viewTreeObserver, false)
}
