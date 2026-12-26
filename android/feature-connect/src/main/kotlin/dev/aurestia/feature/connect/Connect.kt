package dev.aurestia.feature.connect

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.*
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import dev.aurestia.bridge.*
import dev.aurestia.design.*
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.ui.text.input.PasswordVisualTransformation

fun registerConnect(registry: ScreenRegistry) {
    registry.register(RouteKind.Connect) { core, route, open, back ->
        Devices(core, route.text, { open(RouteKind.Settings.route(text = "privacy")) }, back)
    }
}

@Composable
private fun Link(value: Private, title: Int) {
    var visible by remember(value) { mutableStateOf(false) }
    Text(stringResource(title), style = Tokens.type.titleMedium)
    Text(stringResource(R.string.conn_private), color = Tokens.colors.inkMuted)
    TextButton({ visible = !visible }) {
        Text(stringResource(if (visible) R.string.conn_hide else R.string.conn_reveal))
    }
    if (visible) SelectionContainer { Text(value.value) }
}

@Composable
private fun Devices(core: CoreClient, incoming: String?, privacy: () -> Unit, back: () -> Unit) {
    val state by core.connect.collectAsState()
    var remove by remember { mutableStateOf<PeerDevice?>(null) }
    var link by remember(incoming) { mutableStateOf(incoming.orEmpty()) }
    var name by remember { mutableStateOf("") }
    fun send(intent: ConnectIntent) = core.dispatch(Intent.Connect(intent))
    Column {
        PageHeader(stringResource(R.string.conn_title), back) {
            IconButton(privacy) { AppIcon("settings", stringResource(R.string.conn_network)) }
        }
        LazyColumn(Modifier.fillMaxSize().imePadding(), contentPadding = PaddingValues(24.dp),
            verticalArrangement = Arrangement.spacedBy(16.dp)) {
            when (state.relay) {
                is LinkState.Failed, LinkState.Off -> item {
                    Text(stringResource(if (state.relay == LinkState.Off) R.string.conn_relay else R.string.conn_failure))
                    TextButton(privacy) { Text(stringResource(R.string.conn_network)) }
                }
                LinkState.Connecting -> item {
                    Text(stringResource(R.string.conn_loading))
                    LinearProgressIndicator(Modifier.fillMaxWidth())
                }
                LinkState.Online -> Unit
            }
            if (state.devices.isEmpty()) item { Text(stringResource(R.string.conn_empty), color = Tokens.colors.inkMuted) }
            items(state.devices, key = { it.id }) { device ->
                val controlling = state.controlling == device.id
                Text(device.name, style = Tokens.type.titleLarge)
                if (!device.online) Text(stringResource(R.string.conn_offline), color = Tokens.colors.inkMuted)
                else device.playing?.let { Text(it, color = Tokens.colors.inkMuted) }
                Row(Modifier.horizontalScroll(rememberScrollState())) {
                    TextButton({ send(ConnectIntent.Control(if (controlling) null else device.id)) },
                        enabled = device.online || controlling) {
                        Text(stringResource(if (controlling) R.string.conn_stop else R.string.conn_control))
                    }
                    TextButton({ send(ConnectIntent.MoveHere(device.id)) }, enabled = device.online) {
                        Text(stringResource(R.string.conn_here))
                    }
                    TextButton({ send(ConnectIntent.MoveTo(device.id)) }, enabled = device.online) {
                        Text(stringResource(R.string.conn_there))
                    }
                    TextButton({ remove = device }) { Text(stringResource(R.string.conn_remove)) }
                }
            }
            item {
                FilledTonalButton({ send(ConnectIntent.MakePairLink) }, Modifier.heightIn(min = 48.dp)) {
                    Text(stringResource(R.string.conn_make))
                }
                state.pairLink?.let { Link(it, R.string.conn_pair_label) }
            }
            item {
                OutlinedTextField(link, { link = it }, Modifier.fillMaxWidth(), singleLine = true,
                    visualTransformation = PasswordVisualTransformation(), label = { Text(stringResource(R.string.conn_enter)) })
                Row {
                    TextButton({ send(ConnectIntent.Pair(Private(link.trim()))); link = "" }, enabled = link.isNotBlank()) {
                        Text(stringResource(R.string.conn_pair))
                    }
                    if (state.room == null) TextButton({ send(ConnectIntent.JoinRoom(Private(link.trim()))); link = "" },
                        enabled = link.isNotBlank()) { Text(stringResource(R.string.conn_join)) }
                }
            }
            val room = state.room
            if (room == null) item {
                Text(stringResource(R.string.conn_new), style = Tokens.type.titleLarge)
                OutlinedTextField(name, { name = it }, Modifier.fillMaxWidth(), singleLine = true,
                    label = { Text(stringResource(R.string.conn_name)) })
                TextButton({ send(ConnectIntent.CreateRoom(name.trim())); name = "" }, enabled = name.isNotBlank()) {
                    Text(stringResource(R.string.conn_create))
                }
            } else item {
                Text(room.name, style = Tokens.type.titleLarge)
                Text(stringResource(R.string.conn_people, room.people.size), color = Tokens.colors.inkMuted)
                Link(room.link, R.string.conn_room_label)
                if (room.people.any { it.me && it.host }) {
                    Row(verticalAlignment = Alignment.CenterVertically) {
                        Text(stringResource(R.string.conn_guests), Modifier.weight(1f))
                        Switch(room.guestsCanAdd, { send(ConnectIntent.SetRoom(it, room.shareAudio)) })
                    }
                    Row(verticalAlignment = Alignment.CenterVertically) {
                        Text(stringResource(R.string.conn_audio), Modifier.weight(1f))
                        Switch(room.shareAudio, { send(ConnectIntent.SetRoom(room.guestsCanAdd, it)) })
                    }
                }
                TextButton({ send(ConnectIntent.LeaveRoom) }) { Text(stringResource(R.string.conn_leave)) }
            }
        }
    }
    remove?.let { device ->
        AlertDialog({ remove = null }, title = { Text(stringResource(R.string.conn_confirm, device.name)) },
            confirmButton = { TextButton({ remove = null; send(ConnectIntent.Unpair(device.id)) }) {
                Text(stringResource(R.string.conn_remove))
            } }, dismissButton = { TextButton({ remove = null }) { Text(stringResource(R.string.conn_cancel)) } })
    }
}
