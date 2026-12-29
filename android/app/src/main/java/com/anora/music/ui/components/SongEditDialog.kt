package com.anora.music.ui.components

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import com.anora.music.R
import com.anora.music.data.model.Song
import com.anora.music.data.model.SongEdit
import com.anora.music.data.model.SongEdits
import com.anora.music.data.model.edited
import com.anora.music.data.settings.AppSettings

/** Renames a song in this app only. A window of its own for the reason [SongInfoDialog] gives. */
@Composable
internal fun SongEditDialog(song: Song, onDismiss: () -> Unit) {
    val saved = remember { SongEdits.all.value[song.videoId] }
    val shown = remember { song.edited() }
    var title by remember { mutableStateOf(shown.title) }
    var artist by remember { mutableStateOf(shown.artist) }
    var album by remember { mutableStateOf(shown.albumName.orEmpty()) }

    Dialog(onDismissRequest = onDismiss, properties = DialogProperties(usePlatformDefaultWidth = false)) {
        Column(
            Modifier
                .imePadding()
                .width(ALERT_WIDTH)
                .clip(RoundedCornerShape(ALERT_CORNER))
                .background(MaterialTheme.colorScheme.surface)
                .verticalScroll(rememberScrollState()),
        ) {
            Column(
                Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 19.dp),
                verticalArrangement = Arrangement.spacedBy(8.dp),
                horizontalAlignment = Alignment.CenterHorizontally,
            ) {
                Text(
                    text = stringResource(R.string.edit_song),
                    modifier = Modifier.padding(bottom = 6.dp),
                    style = MaterialTheme.typography.bodyLarge.copy(fontSize = 17.sp, fontWeight = FontWeight.W600),
                    color = MaterialTheme.colorScheme.onSurface,
                )
                val next = KeyboardOptions(imeAction = ImeAction.Next)
                PillTextField(title, { title = it }, stringResource(R.string.edit_song_title), keyboardOptions = next)
                PillTextField(artist, { artist = it }, stringResource(R.string.edit_song_artist), keyboardOptions = next)
                PillTextField(album, { album = it }, stringResource(R.string.edit_song_album))
            }
            AlertRule()
            AlertAction(
                label = stringResource(R.string.save),
                emphasised = true,
                enabled = title.isNotBlank(),
                onClick = {
                    AppSettings.setSongEdit(
                        song.videoId,
                        SongEdit(
                            title = title.trim(),
                            artist = artist.trim(),
                            album = album.trim().ifEmpty { null },
                            originalTitle = saved?.originalTitle ?: song.title,
                            originalArtist = saved?.originalArtist ?: song.artist,
                            originalAlbum = if (saved != null) saved.originalAlbum else song.albumName,
                        ),
                    )
                    onDismiss()
                },
            )
            if (saved != null) {
                AlertRule()
                AlertAction(
                    label = stringResource(R.string.revert_to_original),
                    emphasised = false,
                    destructive = true,
                    onClick = {
                        AppSettings.setSongEdit(song.videoId, null)
                        onDismiss()
                    },
                )
            }
            AlertRule()
            AlertAction(label = stringResource(R.string.cancel), emphasised = false, onClick = onDismiss)
        }
    }
}
