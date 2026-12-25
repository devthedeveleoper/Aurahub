import type { User } from '#lib/types';

// See https://svelte.dev/docs/kit/types#app.d.ts
// for information about these interfaces
declare global {
	namespace App {
		interface Error {
			status: number;
			message: string;
			errorId?: string;
		}
		interface Locals {
			user: User | null;
		}
		interface PageState {
			saveToPlaylistVideoId?: string;
			editingVideoId?: string;
			showConsentModal?: boolean;
		}
		// interface PageData {}
		// interface Platform {}
	}
}

export {};
