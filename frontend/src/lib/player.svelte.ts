import { createContext } from 'svelte';

export interface ActiveTrack {
	videoId: string;
	title: string;
	uploader: string;
	embedUrl: string;
	playlistId?: string | null;
	isAdult?: boolean;
}

export class MiniPlayerState {
	track = $state<ActiveTrack | null>(null);
	docked = $state(false);
	slotEl = $state<HTMLElement | null>(null);

	play(track: ActiveTrack) {
		this.track = track;
		this.docked = false;
	}

	dock() {
		if (this.track) {
			this.docked = true;
			this.slotEl = null;
		}
	}

	close() {
		this.track = null;
		this.docked = false;
		this.slotEl = null;
	}
}

export const [getMiniPlayer, setMiniPlayer] = createContext<MiniPlayerState>();
