import { createContext } from 'svelte';
import type { User } from './types';

export class ResidentState {
	user = $state<User | null>(null);
	isLoaded = $state(false);

	setUser(user: User) {
		this.user = user;
		this.isLoaded = true;
		if (typeof window !== 'undefined') {
			localStorage.removeItem('showAdultContent');
		}
	}

	clearUser() {
		this.user = null;
		this.isLoaded = true;
	}
}

export const [getResident, setResident] = createContext<ResidentState>();
