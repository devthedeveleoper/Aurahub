import { createContext } from 'svelte';

export class ContentModeState {
	isAdult = $state(false);
	hasConsent = $state(false);
	isLoaded = $state(false);

	init() {
		if (typeof window !== 'undefined') {
			const storedConsent = localStorage.getItem('aurahub_adult_consent') === 'true';
			const storedMode = localStorage.getItem('aurahub_content_mode');
			this.hasConsent = storedConsent;
			// Adult content is only enabled if user explicitly chose adult mode AND consented
			this.isAdult = storedConsent && storedMode === 'adult';
			this.isLoaded = true;
		}
	}

	grantAdultConsent() {
		if (typeof window !== 'undefined') {
			localStorage.setItem('aurahub_adult_consent', 'true');
		}
		this.hasConsent = true;
	}

	revokeAdultConsent() {
		if (typeof window !== 'undefined') {
			localStorage.removeItem('aurahub_adult_consent');
			localStorage.setItem('aurahub_content_mode', 'general');
		}
		this.hasConsent = false;
		this.isAdult = false;
	}

	setMode(adult: boolean) {
		if (adult && !this.hasConsent) {
			this.grantAdultConsent();
		}
		if (typeof window !== 'undefined') {
			localStorage.setItem('aurahub_content_mode', adult ? 'adult' : 'general');
		}
		this.isAdult = adult;
	}

	toggle(onRequestConsent?: () => void) {
		if (!this.isAdult) {
			if (!this.hasConsent) {
				onRequestConsent?.();
				return;
			}
			this.setMode(true);
		} else {
			this.setMode(false);
		}
	}
}

export function isAdultModeBrowser(): boolean {
	if (typeof window === 'undefined') return false;
	try {
		return (
			localStorage.getItem('aurahub_adult_consent') === 'true' &&
			localStorage.getItem('aurahub_content_mode') === 'adult'
		);
	} catch {
		return false;
	}
}

export const [getContentMode, setContentModeCtx] = createContext<ContentModeState>();
