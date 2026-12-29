package com.anora.music.ui.screens

import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.Computer
import androidx.compose.material.icons.rounded.Laptop
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import android.content.Intent
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.core.net.toUri
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.anora.music.R
import com.anora.music.connect.LanConnect
import com.anora.music.connect.PairedDevice
import com.anora.music.ui.components.IosSwitch
import com.anora.music.ui.components.PillTextField
import com.anora.music.ui.icons.SfIcons

/**
 * Settings' way in to Anora Connect, under Listen Together: the PCs this
 * phone plays with, and how many of them are here right now.
 */
@Composable
internal fun ConnectSettingsRow(onClick: () -> Unit) {
    val enabled by LanConnect.enabled.collectAsStateWithLifecycle()
    val peers by LanConnect.peers.collectAsStateWithLifecycle()
    val paired by LanConnect.paired.collectAsStateWithLifecycle()
    SettingsRow(
        icon = Icons.Rounded.Laptop,
        title = stringResource(R.string.connect_to_pc),
        subtitle = when {
            !enabled -> stringResource(R.string.connect_off)
            peers.isNotEmpty() -> stringResource(R.string.connect_connected_to, peers.joinToString { it.name })
            paired.isNotEmpty() -> stringResource(R.string.connect_paired_count, paired.size)
            else -> stringResource(R.string.connect_subtitle)
        },
        onClick = onClick,
    )
}

/**
 * Settings → Connect to PC: the computers this phone is paired with, those
 * nearby it can be paired with, and what it calls itself there. A computer
 * answers while its Anora has "Add a Phone" open or already knows a phone.
 */
@Composable
fun ConnectScreen(contentPadding: PaddingValues, modifier: Modifier = Modifier) {
    val enabled by LanConnect.enabled.collectAsStateWithLifecycle()
    val name by LanConnect.name.collectAsStateWithLifecycle()
    val peers by LanConnect.peers.collectAsStateWithLifecycle()
    val paired by LanConnect.paired.collectAsStateWithLifecycle()
    val speakerPeer by LanConnect.speakerPeer.collectAsStateWithLifecycle()
    val nearby by LanConnect.nearby.collectAsStateWithLifecycle()
    val pairingWith by LanConnect.pairingWith.collectAsStateWithLifecycle()
    LaunchedEffect(enabled) {
        if (enabled) LanConnect.searchNearby()
    }
    var editingName by remember { mutableStateOf<String?>(null) }

    Column(
        modifier = modifier
            .fillMaxWidth()
            .verticalScroll(rememberScrollState())
            .padding(contentPadding),
    ) {
        SettingsPageTitle(stringResource(R.string.connect_to_pc))

        SettingsGroup {
            SettingsRow(
                icon = SfIcons.Wifi,
                title = stringResource(R.string.connect_to_pc),
                subtitle = stringResource(R.string.connect_subtitle),
                trailing = { IosSwitch(checked = enabled, onCheckedChange = LanConnect::setEnabled) },
                onClick = { LanConnect.setEnabled(!enabled) },
            )
            RowDivider()
            val editing = editingName
            if (editing == null) {
                SettingsRow(
                    icon = SfIcons.Phone,
                    title = stringResource(R.string.connect_this_phone),
                    value = name,
                    onClick = { editingName = name },
                )
            } else {
                Column(Modifier.padding(horizontal = 16.dp, vertical = 10.dp)) {
                    PillTextField(
                        value = editing,
                        onValueChange = { editingName = it.take(60) },
                        placeholder = stringResource(R.string.connect_this_phone),
                    )
                    TextButton(onClick = {
                        LanConnect.rename(editing.takeIf { it.isNotBlank() })
                        editingName = null
                    }) { Text(stringResource(R.string.save)) }
                }
            }
        }

        SettingsGroup(header = stringResource(R.string.connect_your_pcs)) {
            if (paired.isEmpty()) {
                SettingsRow(
                    icon = Icons.Rounded.Computer,
                    title = stringResource(R.string.connect_no_pcs),
                    subtitle = stringResource(R.string.connect_how_to_pair),
                )
            } else {
                paired.forEachIndexed { index, device ->
                    if (index > 0) RowDivider()
                    val peer = peers.firstOrNull { it.id == device.id }
                    PairedRow(
                        device = device,
                        subtitle = when {
                            speakerPeer == device.id -> stringResource(R.string.connect_playing_on, peer?.name ?: device.name)
                            peer != null -> peer.state?.track?.takeIf { peer.state?.active == true }
                                ?.let { stringResource(R.string.connect_peer_playing, it.title) }
                                ?: stringResource(R.string.connect_peer_connected)
                            else -> stringResource(R.string.connect_peer_away)
                        },
                    )
                }
            }
        }

        if (nearby.isNotEmpty()) {
            SettingsGroup(header = stringResource(R.string.connect_nearby)) {
                nearby.forEachIndexed { index, computer ->
                    if (index > 0) RowDivider()
                    val asking = pairingWith == computer.id
                    SettingsRow(
                        icon = Icons.Rounded.Computer,
                        title = computer.name,
                        subtitle = if (asking) stringResource(R.string.connect_click_allow, computer.name) else null,
                        trailing = {
                            TextButton(enabled = pairingWith == null, onClick = { LanConnect.pair(computer) }) {
                                Text(stringResource(R.string.connect_pair_accept))
                            }
                        },
                        onClick = { LanConnect.pair(computer) },
                    )
                }
            }
        }

        // No PC app yet: where to get it.
        val context = LocalContext.current
        SettingsGroup {
            SettingsRow(
                icon = SfIcons.Download,
                title = stringResource(R.string.connect_download_pc),
                subtitle = stringResource(R.string.connect_download_pc_subtitle),
                onClick = {
                    runCatching {
                        context.startActivity(
                            Intent(Intent.ACTION_VIEW, PC_APP_URL.toUri()).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK),
                        )
                    }
                },
            )
        }

        Text(
            text = stringResource(R.string.connect_footer),
            style = MaterialTheme.typography.bodySmall,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
            modifier = Modifier.padding(horizontal = 32.dp, vertical = 8.dp),
        )
    }
}

/** The Anora desktop app: its releases are on this page. */
private const val PC_APP_URL = "https://github.com/skidium/Anora"

@Composable
private fun PairedRow(device: PairedDevice, subtitle: String) {
    SettingsRow(
        icon = Icons.Rounded.Computer,
        title = device.name,
        subtitle = subtitle,
        trailing = {
            TextButton(onClick = { LanConnect.forget(device.id) }) {
                Text(stringResource(R.string.connect_forget))
            }
        },
    )
}
