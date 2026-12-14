#if os(iOS)
import Foundation
import GXKit
import MusicKit

/// The `apple_music` tool: the Apple Music catalog, the person's library, and the Music
/// app's player (`SystemMusicPlayer`, so music keeps playing after Genesis X closes).
/// The catalog needs MusicKit turned on for the app's identifier (see ios/README.md),
/// and playing from it an Apple Music subscription.
final class MusicService: @unchecked Sendable {
    private var allowed: Bool { MusicAuthorization.currentStatus == .authorized }

    func authorize() async throws {
        if allowed { return }
        guard await MusicAuthorization.request() == .authorized else { throw notAllowed("Media & Apple Music") }
    }

    func run(_ action: String, _ a: DeviceArgs) async throws -> JSONValue {
        guard allowed else { throw notAllowed("Media & Apple Music") }
        switch action {
        case "search": return try await search(a)
        case "library": return try await library(a)
        case "recently_played":
            var r = MusicRecentlyPlayedRequest<Song>()
            r.limit = a.limit(default: 25, max: 100)
            return ["songs": .array(try await r.response().items.map(json))]
        case "now_playing": return nowPlaying()
        case "play":
            let p = SystemMusicPlayer.shared
            if let id = a.string("id") {
                let shuffle = a.bool("shuffle")
                switch (a.string("kind") ?? "song", a.bool("library") ?? false) {
                case ("song", false): try await play(catalogSong(id), shuffle)
                case ("song", true): try await play(librarySong(id), shuffle)
                case ("album", false): try await play(catalogAlbum(id), shuffle)
                case ("album", true): try await play(libraryAlbum(id), shuffle)
                case ("playlist", false): try await play(catalogPlaylist(id), shuffle)
                case ("playlist", true): try await play(libraryPlaylist(id), shuffle)
                case ("station", _): try await play(catalogStation(id), shuffle)
                case (let k, _): throw DeviceError("cannot play a \(k); play a song, album, playlist or station")
                }
            } else {
                try await p.play()
            }
            try? await Task.sleep(nanoseconds: 500_000_000)
            return nowPlaying()
        case "pause":
            SystemMusicPlayer.shared.pause()
            return nowPlaying()
        case "next":
            try await SystemMusicPlayer.shared.skipToNextEntry()
            return nowPlaying()
        case "previous":
            try await SystemMusicPlayer.shared.skipToPreviousEntry()
            return nowPlaying()
        case "add_to_library":
            let id = try a.require("id")
            switch a.string("kind") ?? "song" {
            case "song": try await MusicLibrary.shared.add(catalogSong(id))
            case "album": try await MusicLibrary.shared.add(catalogAlbum(id))
            case "playlist": try await MusicLibrary.shared.add(catalogPlaylist(id))
            case let k: throw DeviceError("cannot add a \(k) to the library; add a song, album or playlist")
            }
            return ["added": .string(id)]
        case "create_playlist":
            let ids = (a.strings("song_ids") ?? []).map { MusicItemID($0) }
            var songs: [Song] = []
            if !ids.isEmpty {
                songs = Array(try await MusicCatalogResourceRequest<Song>(matching: \.id, memberOf: ids).response().items)
            }
            let p = try await MusicLibrary.shared.createPlaylist(name: a.require("name"), description: a.string("description"), authorDisplayName: nil, items: songs)
            return ["playlist": json(p), "songs": .number(Double(songs.count))]
        case "add_to_playlist":
            let playlist = try await libraryPlaylist(a.require("playlist_id"))
            let id = try a.require("id")
            let song: Song
            if a.bool("library") ?? false {
                song = try await librarySong(id)
            } else {
                song = try await catalogSong(id)
            }
            let p = try await MusicLibrary.shared.add(song, to: playlist)
            return ["playlist": json(p), "added": .string(song.title)]
        default:
            throw unknownAction("apple_music", action)
        }
    }

    private func play<T: PlayableMusicItem>(_ item: T, _ shuffle: Bool?) async throws {
        let p = SystemMusicPlayer.shared
        p.queue = [item]
        if let shuffle { p.state.shuffleMode = shuffle ? .songs : .off }
        try await p.play()
    }

    private func search(_ a: DeviceArgs) async throws -> JSONValue {
        let kinds = a.strings("types").flatMap { $0.isEmpty ? nil : $0 } ?? ["songs", "albums", "artists", "playlists"]
        var types: [any MusicCatalogSearchable.Type] = []
        if kinds.contains("songs") { types.append(Song.self) }
        if kinds.contains("albums") { types.append(Album.self) }
        if kinds.contains("artists") { types.append(Artist.self) }
        if kinds.contains("playlists") { types.append(Playlist.self) }
        if kinds.contains("stations") { types.append(Station.self) }
        var r = MusicCatalogSearchRequest(term: try a.require("query"), types: types)
        r.limit = a.limit(default: 10, max: 25)
        let res = try await r.response()
        var o: [String: JSONValue] = [:]
        if kinds.contains("songs") { o["songs"] = .array(res.songs.map(json)) }
        if kinds.contains("albums") { o["albums"] = .array(res.albums.map(json)) }
        if kinds.contains("artists") { o["artists"] = .array(res.artists.map { ["id": .string($0.id.rawValue), "name": .string($0.name)] }) }
        if kinds.contains("playlists") { o["playlists"] = .array(res.playlists.map(json)) }
        if kinds.contains("stations") { o["stations"] = .array(res.stations.map { ["id": .string($0.id.rawValue), "name": .string($0.name)] }) }
        return .object(o)
    }

    private func library(_ a: DeviceArgs) async throws -> JSONValue {
        let limit = a.limit(default: 25, max: 200)
        let q = a.string("query")
        switch a.string("kind") ?? "song" {
        case "song":
            var r = MusicLibraryRequest<Song>()
            r.limit = limit
            if let q { r.filter(text: q) }
            return ["songs": .array(try await r.response().items.map(json))]
        case "album":
            var r = MusicLibraryRequest<Album>()
            r.limit = limit
            if let q { r.filter(text: q) }
            return ["albums": .array(try await r.response().items.map(json))]
        case "playlist":
            var r = MusicLibraryRequest<Playlist>()
            r.limit = limit
            if let q { r.filter(text: q) }
            return ["playlists": .array(try await r.response().items.map(json))]
        case "artist":
            var r = MusicLibraryRequest<Artist>()
            r.limit = limit
            if let q { r.filter(text: q) }
            return ["artists": .array(try await r.response().items.map { ["id": .string($0.id.rawValue), "name": .string($0.name)] })]
        case let k:
            throw DeviceError("the library has songs, albums, playlists and artists, not \(k)")
        }
    }

    private func nowPlaying() -> JSONValue {
        let p = SystemMusicPlayer.shared
        var o: [String: JSONValue] = ["state": .string(String(describing: p.state.playbackStatus))]
        if let e = p.queue.currentEntry {
            o["title"] = .string(e.title)
            if let s = e.subtitle { o["subtitle"] = .string(s) }
            if case .song(let song)? = e.item { o["song"] = json(song) }
            o["position_s"] = .number(p.playbackTime.rounded())
        }
        return .object(o)
    }

    // MARK: Items by id

    private func notFound(_ kind: String, _ id: String) -> DeviceError { DeviceError("no \(kind) with id \(id)") }

    private func catalogSong(_ id: String) async throws -> Song {
        guard let x = try await MusicCatalogResourceRequest<Song>(matching: \.id, equalTo: MusicItemID(id)).response().items.first else { throw notFound("song", id) }
        return x
    }

    private func catalogAlbum(_ id: String) async throws -> Album {
        guard let x = try await MusicCatalogResourceRequest<Album>(matching: \.id, equalTo: MusicItemID(id)).response().items.first else { throw notFound("album", id) }
        return x
    }

    private func catalogPlaylist(_ id: String) async throws -> Playlist {
        guard let x = try await MusicCatalogResourceRequest<Playlist>(matching: \.id, equalTo: MusicItemID(id)).response().items.first else { throw notFound("playlist", id) }
        return x
    }

    private func catalogStation(_ id: String) async throws -> Station {
        guard let x = try await MusicCatalogResourceRequest<Station>(matching: \.id, equalTo: MusicItemID(id)).response().items.first else { throw notFound("station", id) }
        return x
    }

    private func librarySong(_ id: String) async throws -> Song {
        var r = MusicLibraryRequest<Song>()
        r.filter(matching: \.id, equalTo: MusicItemID(id))
        guard let x = try await r.response().items.first else { throw notFound("song in the library", id) }
        return x
    }

    private func libraryAlbum(_ id: String) async throws -> Album {
        var r = MusicLibraryRequest<Album>()
        r.filter(matching: \.id, equalTo: MusicItemID(id))
        guard let x = try await r.response().items.first else { throw notFound("album in the library", id) }
        return x
    }

    private func libraryPlaylist(_ id: String) async throws -> Playlist {
        var r = MusicLibraryRequest<Playlist>()
        r.filter(matching: \.id, equalTo: MusicItemID(id))
        guard let x = try await r.response().items.first else { throw notFound("playlist in the library", id) }
        return x
    }

    // MARK: JSON

    private func json(_ s: Song) -> JSONValue {
        var o: [String: JSONValue] = ["id": .string(s.id.rawValue), "title": .string(s.title), "artist": .string(s.artistName)]
        if let a = s.albumTitle { o["album"] = .string(a) }
        if let d = s.duration { o["duration_s"] = .number(d.rounded()) }
        return .object(o)
    }

    private func json(_ a: Album) -> JSONValue {
        var o: [String: JSONValue] = ["id": .string(a.id.rawValue), "title": .string(a.title), "artist": .string(a.artistName)]
        if let n = a.trackCount as Int? { o["tracks"] = .number(Double(n)) }
        if let d = a.releaseDate { o["released"] = .string(DeviceDates.day(d)) }
        return .object(o)
    }

    private func json(_ p: Playlist) -> JSONValue {
        var o: [String: JSONValue] = ["id": .string(p.id.rawValue), "name": .string(p.name)]
        if let c = p.curatorName { o["curator"] = .string(c) }
        return .object(o)
    }
}
#endif
