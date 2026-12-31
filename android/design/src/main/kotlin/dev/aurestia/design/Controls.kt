package dev.aurestia.design

import androidx.compose.foundation.*
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusProperties
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.input.key.*
import androidx.compose.ui.input.InputMode
import androidx.compose.ui.platform.LocalInputModeManager
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.*
import androidx.compose.ui.text.input.VisualTransformation
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.DpOffset
import androidx.compose.ui.unit.dp

@Composable
fun Modifier.focusOutline(): Modifier {
    var focused by remember { mutableStateOf(false) }
    val outline = if (focused) Modifier.border(2.dp, Tokens.colors.focus, Tokens.shapes.small) else Modifier
    return onFocusChanged { focused = it.isFocused }.then(outline)
}

@Composable
fun PageHeader(title: String, onBack: (() -> Unit)? = null, actions: @Composable RowScope.() -> Unit = {}) {
    Row(Modifier.fillMaxWidth().heightIn(min = 64.dp).padding(horizontal = 12.dp), verticalAlignment = Alignment.CenterVertically) {
        if (onBack != null) IconButton(onClick = onBack) { AppIcon("arrow-left", stringResource(R.string.design_back)) }
        else Spacer(Modifier.width(12.dp))
        Text(title, Modifier.weight(1f).semantics { heading() }, style = Tokens.type.headlineLarge,
            maxLines = 2, overflow = TextOverflow.Ellipsis)
        actions()
    }
}

@Composable
fun EmptyState(title: String, message: String = "", modifier: Modifier = Modifier, icon: String = "music-note",
               action: @Composable () -> Unit = {}) {
    Column(modifier.fillMaxSize().padding(24.dp), horizontalAlignment = Alignment.CenterHorizontally,
        verticalArrangement = Arrangement.spacedBy(12.dp, Alignment.CenterVertically)) {
        AppIcon(icon, tint = Tokens.colors.accent, modifier = Modifier.size(36.dp))
        Text(title, style = Tokens.type.titleLarge, textAlign = TextAlign.Center)
        if (message.isNotEmpty()) Text(message, color = Tokens.colors.inkMuted, textAlign = TextAlign.Center)
        action()
    }
}

@Composable
fun Chip(label: String, selected: Boolean = false, modifier: Modifier = Modifier, onClick: () -> Unit) {
    FilterChip(selected, onClick, { Text(label) }, modifier.heightIn(min = 48.dp), border = null,
        colors = FilterChipDefaults.filterChipColors(containerColor = Tokens.colors.surfaceRaised))
}

@Composable
fun Segmented(options: List<String>, selected: Int, modifier: Modifier = Modifier, onSelect: (Int) -> Unit) {
    Row(modifier.horizontalScroll(rememberScrollState()).selectableGroup(), horizontalArrangement = Arrangement.spacedBy(4.dp)) {
        options.forEachIndexed { i, label ->
            val active = i == selected
            Box(Modifier.sizeIn(minWidth = 48.dp, minHeight = 48.dp).focusOutline()
                .selectable(active, role = Role.Tab) { onSelect(i) },
                contentAlignment = Alignment.Center) {
                val bg = if (active) Modifier.background(Tokens.colors.accentSoft, Tokens.shapes.small) else Modifier
                Text(label, bg.padding(horizontal = 12.dp, vertical = 8.dp),
                    color = if (active) Tokens.colors.accentSoftInk else Tokens.colors.inkMuted, style = Tokens.type.labelLarge)
            }
        }
    }
}

@Composable
fun AppMenu(expanded: Boolean, onDismiss: () -> Unit, content: @Composable ColumnScope.() -> Unit) {
    DropdownMenu(expanded, onDismiss, offset = DpOffset(0.dp, 4.dp), shape = Tokens.shapes.medium,
        containerColor = Tokens.colors.surfaceRaised, tonalElevation = 0.dp,
        border = BorderStroke(1.dp, Tokens.colors.border), content = content)
}

@Composable
fun Dropdown(options: List<String>, selected: Int, modifier: Modifier = Modifier, onSelect: (Int) -> Unit) {
    var expanded by remember(options.isEmpty()) { mutableStateOf(false) }
    val current = options.getOrNull(selected)?.takeIf { it.isNotBlank() }
    val firstFocus = remember { FocusRequester() }
    // A popup has its own Android window and may still be in touch mode
    // when the trigger received a keyboard action.
    val keyboard = LocalInputModeManager.current.inputMode == InputMode.Keyboard
    // A bound of its own: in a row that scrolls sideways the label would otherwise get no room at all.
    Box(modifier.widthIn(max = 280.dp)) {
        TextButton({ expanded = true }, enabled = options.isNotEmpty(),
            modifier = Modifier.heightIn(min = 48.dp).focusOutline().onPreviewKeyEvent {
                if (it.type == KeyEventType.KeyDown && it.key == Key.DirectionDown && it.isAltPressed && options.isNotEmpty()) {
                    expanded = true
                    true
                } else false
            }) {
            Text(current ?: stringResource(R.string.design_choose), Modifier.weight(1f, fill = false),
                maxLines = 1, overflow = TextOverflow.Ellipsis)
            Spacer(Modifier.width(6.dp))
            AppIcon("alt-arrow-down", modifier = Modifier.size(18.dp))
        }
        AppMenu(expanded, { expanded = false }) {
            val focusIndex = selected.takeIf { it in options.indices } ?: 0
            options.forEachIndexed { i, label ->
                val active = i == selected
                DropdownMenuItem(text = { Text(label, modifier = Modifier.padding(vertical = 6.dp)) },
                    onClick = { expanded = false; onSelect(i) },
                    trailingIcon = { if (active) AppIcon("check", tint = Tokens.colors.accent) },
                    modifier = Modifier.heightIn(min = 48.dp)
                        .then(if (i == focusIndex) Modifier.focusRequester(firstFocus) else Modifier)
                        .then(if (keyboard) Modifier.focusProperties { canFocus = true } else Modifier)
                        .focusOutline().semantics { this.selected = active })
            }
            if (expanded && keyboard && options.isNotEmpty()) {
                LaunchedEffect(focusIndex) { firstFocus.requestFocus() }
            }
        }
    }
}

@Composable
fun Notices(state: SnackbarHostState, modifier: Modifier = Modifier) = SnackbarHost(state, modifier)

/** A shaded text field without lines. It brightens while it has the keyboard. */
@Composable
fun Field(
    value: String, onChange: (String) -> Unit, modifier: Modifier = Modifier, singleLine: Boolean = false,
    label: (@Composable () -> Unit)? = null, placeholder: (@Composable () -> Unit)? = null,
    leadingIcon: (@Composable () -> Unit)? = null, trailingIcon: (@Composable () -> Unit)? = null,
    visualTransformation: VisualTransformation = VisualTransformation.None,
    keyboardOptions: KeyboardOptions = KeyboardOptions.Default,
    keyboardActions: KeyboardActions = KeyboardActions.Default,
    maxLines: Int = if (singleLine) 1 else Int.MAX_VALUE,
) = TextField(value, onChange, modifier, singleLine = singleLine, maxLines = maxLines, label = label,
    placeholder = placeholder, leadingIcon = leadingIcon, trailingIcon = trailingIcon,
    visualTransformation = visualTransformation, keyboardOptions = keyboardOptions, keyboardActions = keyboardActions,
    shape = Tokens.shapes.large, colors = fieldColors())

@Composable
fun fieldColors(): TextFieldColors {
    val c = Tokens.colors
    return TextFieldDefaults.colors(
        focusedContainerColor = c.accentSoft, unfocusedContainerColor = c.surfaceRaised,
        focusedTextColor = c.accentSoftInk, unfocusedTextColor = c.ink, cursorColor = c.accentSoftInk,
        focusedPlaceholderColor = c.accentSoftInk, unfocusedPlaceholderColor = c.inkMuted,
        focusedLabelColor = c.accentSoftInk, unfocusedLabelColor = c.inkMuted,
        focusedLeadingIconColor = c.accentSoftInk, unfocusedLeadingIconColor = c.inkMuted,
        focusedTrailingIconColor = c.accentSoftInk, unfocusedTrailingIconColor = c.inkMuted,
        focusedIndicatorColor = Color.Transparent, unfocusedIndicatorColor = Color.Transparent,
    )
}
