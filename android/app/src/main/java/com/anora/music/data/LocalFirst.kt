package com.anora.music.data

import android.content.Context
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.LifecycleEventObserver
import androidx.lifecycle.ProcessLifecycleOwner
import com.anora.music.data.model.Song
import com.anora.music.data.model.unedited
import com.anora.music.data.settings.AppSettings
import com.anora.music.data.sources.TrackMatcher
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.collectLatest
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.launch

/** Plays the phone's own file of a song, wherever the song was started from. Off until asked for in Settings. */
object LocalFirst {

    /** The phone's files by title. Empty while the setting is off. */
    @Volatile
    private var files: Map<String, List<Song>> = emptyMap()

    fun install(context: Context) {
        val scope = CoroutineScope(Dispatchers.IO)
        // Coming back to the app is when files may have been added, or the permission to read them given.
        val opened = MutableStateFlow(0)
        ProcessLifecycleOwner.get().lifecycle.addObserver(
            LifecycleEventObserver { _, event -> if (event == Lifecycle.Event.ON_START) opened.value++ },
        )
        scope.launch {
            combine(
                AppSettings.preferLocalMusic, AppSettings.localMusicFolderUri, AppSettings.filterNonMusicAudio, opened,
            ) { on, _, _, _ -> on }
                .collectLatest { on -> setFiles(if (on) LocalMediaRepository.getLocalMusic(context) else emptyList()) }
        }
    }

    internal fun setFiles(songs: List<Song>) {
        files = songs.filter { it.localUri != null }.groupBy { TrackMatcher.titleKey(it.title, it.artist) }
    }

    /** The phone's own file of [song], or null when it has none or [song] is a file already. */
    fun fileOf(song: Song): Song? {
        val known = files
        if (known.isEmpty() || song.localUri != null || song.isVideo || song.isPodcast) return null
        val wanted = TrackMatcher.targetOf(song.unedited())
        return known[TrackMatcher.titleKey(wanted.title, wanted.artist)]?.firstOrNull { file ->
            val sameLength = wanted.durationSec == null || TrackMatcher.secondsOf(file.durationText) == null ||
                TrackMatcher.withinSeconds(file, wanted, 3)
            sameLength && TrackMatcher.sharesArtist(wanted.artist, file.artist) && TrackMatcher.score(file, wanted) != null
        }
    }

    /** The file at [uri] is gone. */
    fun forget(uri: String?) {
        if (uri != null) files = files.mapValues { (_, songs) -> songs.filterNot { it.localUri == uri } }
    }
}
