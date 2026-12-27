import type { UserSummary } from './user';

export type VideoVisibility = 'public' | 'unlisted' | 'private';

export interface Video {
	id: string;
	title: string;
	description?: string;
	thumbnailUrl?: string;
	streamtapeUrl?: string;
	fileId?: string;
	views?: number;
	likes?: number;
	dislikes?: number;
	isShort?: boolean;
	isAdult?: boolean;
	category?: string;
	tags?: string[];
	visibility?: VideoVisibility;
	createdAt?: string;
	uploader?: UserSummary;
	uploaderId?: string;
}

export interface TmdbCastMember {
	id?: number;
	name: string;
	character?: string;
	profileUrl?: string | null;
}

export interface TmdbMetadata {
	id: number;
	mediaType: 'movie' | 'tv';
	title: string;
	originalTitle?: string;
	overview?: string;
	posterUrl?: string | null;
	backdropUrl?: string | null;
	releaseDate?: string;
	year?: number | null;
	voteAverage?: number | null;
	voteCount?: number | null;
	runtime?: number | null;
	genres?: string[];
	cast?: TmdbCastMember[];
	season?: number | null;
	episode?: number | null;
	episodeTitle?: string | null;
	url?: string;
}

export interface VideoDetail extends Video {
	liked?: boolean;
	saved?: boolean;
	isUploader?: boolean;
	tmdb?: TmdbMetadata | null;
}

export interface VideoListResponse {
	videos: Video[];
	total?: number;
	page?: number;
	limit?: number;
	hasMore?: boolean;
}
