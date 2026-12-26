package com.willlauer.summit.data

import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable

// Wire format of Summit for Mac's phone API (perform/server, in Summit.app; originally src/summit/server.py). Only what the phone uses; unknown keys are ignored.

@Serializable
data class Track(
    val id: String,
    val artist: String? = null,
    val title: String? = null,
    val album: String? = null,
    val dur: Int = 0,
    val ext: String? = null,
    val bpm: Int? = null,
    val key: String? = null,
    val audition: Double = 0.0,
    val liked: Boolean = false,
    val added: Long = 0,
    val no: Int? = null,   // album order (from the file name)
) {
    val name get() = title ?: "Untitled"
    val by get() = artist ?: "Unknown Artist"
}

@Serializable
data class Space(val x: List<Float>, val y: List<Float>, val c: List<Int>, val f: List<Int>, val xyz: List<List<Float>>? = null)

@Serializable
data class Group(val id: Int, val label: String? = null, val family: Int? = null)

@Serializable
data class SpaceInfo(val key: String, val label: String)

@Serializable
data class Playlist(val id: Int, val name: String, val kind: String = "playlist", val ids: List<String>, val version: Int = 0, val updated: Double? = null,
                    val folder: Int? = null)

/** A folder of playlists (nestable, made on the desktop). The rekordbox export mirrors the tree. */
@Serializable
data class Folder(val id: Int, val name: String, val parent: Int? = null)

@Serializable
data class LibraryPayload(
    val tracks: List<Track>,
    val spaces: Map<String, Space> = emptyMap(),
    val clusters: Map<String, List<Group>> = emptyMap(),
    val families: Map<String, List<Group>> = emptyMap(),
    val spaceList: List<SpaceInfo> = emptyList(),
    val defaultSpace: String = "combined",
    val playlists: List<Playlist> = emptyList(),
    val folders: List<Folder> = emptyList(),
    val liked: List<String> = emptyList(),
    val card: CardInfo? = null,   // only in Summit/library.json on a synced card (data/Card.kt)
)

@Serializable
data class SearchHit(val i: Int, val score: Double = 0.0, val id: String? = null)

@Serializable
data class Created(val id: Int, val version: Int = 1)

@Serializable
data class Conflict(val conflict: Boolean = true, val playlist: Playlist)

@Serializable
data class OfflineTrack(val id: String, val bytes: Long)

@Serializable
data class OfflineSet(@SerialName("budget_mb") val budgetMb: Int, val bytes: Long, val tracks: List<OfflineTrack>)
