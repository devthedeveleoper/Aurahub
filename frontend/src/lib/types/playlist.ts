import type { TmdbMetadata, Video } from './video';

export interface Playlist {
	id: string;
	title: string;
	description?: string;
	isPublic?: boolean;
	ownerId?: string;
	videoCount?: number;
	videos?: Video[];
	createdAt?: string;
	tmdb?: TmdbMetadata | null;
}

export interface PlaylistResponse {
	playlist: Playlist;
	videos: Video[];
}
