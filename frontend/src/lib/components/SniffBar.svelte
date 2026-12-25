<script lang="ts">
	import { goto } from '$app/navigation';
	import { fetchApi } from '#lib/postbox';
	import { resolveAvatar } from '#lib/avatar';
	import VideoThumbnail from '#lib/components/StampFrame.svelte';
	import { Search, Film, User as UserIcon, ArrowRight } from 'lucide-svelte';

	interface AutocompleteVideo {
		id: string;
		fileId?: string;
		title: string;
		thumbnailUrl?: string;
		category?: string;
		uploader_username?: string;
	}

	interface AutocompleteUser {
		id: string;
		username: string;
		avatar?: string;
	}

	let {
		autofocus = false,
		placeholder = 'Search videos...',
		class: className = '',
		onSearchSubmitted
	}: {
		autofocus?: boolean;
		placeholder?: string;
		class?: string;
		onSearchSubmitted?: () => void;
	} = $props();

	let query = $state('');
	let isOpen = $state(false);
	let isLoading = $state(false);
	let videos = $state<AutocompleteVideo[]>([]);
	let users = $state<AutocompleteUser[]>([]);
	let selectedIndex = $state(-1);
	let containerRef = $state<HTMLDivElement | null>(null);
	let debounceTimer: ReturnType<typeof setTimeout> | null = null;

	let totalItems = $derived(videos.length + users.length + (query.trim() ? 1 : 0));

	function handleInput(e: Event) {
		const target = e.target as HTMLInputElement;
		query = target.value;
		selectedIndex = -1;

		if (debounceTimer) clearTimeout(debounceTimer);

		if (query.trim().length < 2) {
			videos = [];
			users = [];
			isOpen = false;
			return;
		}

		isLoading = true;
		debounceTimer = setTimeout(async () => {
			try {
				const res = await fetchApi(`/search/autocomplete?q=${encodeURIComponent(query.trim())}`);
				videos = res.videos || [];
				users = res.users || [];
				isOpen = videos.length > 0 || users.length > 0;
			} catch (err) {
				console.error('Autocomplete fetch error:', err);
			} finally {
				isLoading = false;
			}
		}, 150);
	}

	function handleKeydown(e: KeyboardEvent) {
		if (!isOpen && e.key !== 'Enter') {
			if (e.key === 'ArrowDown' && query.trim().length >= 2) {
				isOpen = true;
			}
			return;
		}

		if (e.key === 'ArrowDown') {
			e.preventDefault();
			selectedIndex = (selectedIndex + 1) % totalItems;
		} else if (e.key === 'ArrowUp') {
			e.preventDefault();
			selectedIndex = (selectedIndex - 1 + totalItems) % totalItems;
		} else if (e.key === 'Escape') {
			isOpen = false;
			selectedIndex = -1;
		} else if (e.key === 'Enter') {
			if (selectedIndex >= 0) {
				e.preventDefault();
				executeSelection(selectedIndex);
			} else {
				submitSearch();
			}
		}
	}

	function executeSelection(index: number) {
		if (index < videos.length) {
			const video = videos[index];
			goto(`/watch/${video.fileId || video.id}`);
			closeDropdown();
		} else if (index < videos.length + users.length) {
			const user = users[index - videos.length];
			goto(`/profile/${user.username}`);
			closeDropdown();
		} else {
			submitSearch();
		}
	}

	function submitSearch() {
		if (!query.trim()) return;
		closeDropdown();
		goto(`/search?q=${encodeURIComponent(query.trim())}`);
		onSearchSubmitted?.();
	}

	function closeDropdown() {
		isOpen = false;
		selectedIndex = -1;
	}

	// Handle clicking outside to dismiss
	function handleDocumentClick(e: MouseEvent) {
		if (containerRef && !containerRef.contains(e.target as Node)) {
			closeDropdown();
		}
	}
</script>

<svelte:window onclick={handleDocumentClick} />

<div bind:this={containerRef} class="relative w-full {className}">
	<form
		onsubmit={(e) => {
			e.preventDefault();
			submitSearch();
		}}
		class="relative w-full"
	>
		<Search class="pointer-events-none absolute top-1/2 left-3 h-4 w-4 -translate-y-1/2 text-[var(--text-2)]" />
		<input
			type="search"
			value={query}
			oninput={handleInput}
			onkeydown={handleKeydown}
			onfocus={() => {
				if (videos.length > 0 || users.length > 0) isOpen = true;
			}}
			{placeholder}
			aria-label={placeholder}
			class="h-9 w-full rounded-[6px] border border-[var(--border)] bg-[var(--surface)] py-1.5 pr-9 pl-9 text-sm text-[var(--text)] placeholder:text-[var(--text-2)] transition-colors duration-150 focus:border-[var(--accent)] focus:bg-[var(--bg)] focus:outline-none"
			autocomplete="off"
			spellcheck="false"
		/>
		{#if !query}
			<span class="pointer-events-none absolute top-1/2 right-2.5 hidden -translate-y-1/2 items-center rounded-[6px] border border-[var(--border)] bg-[var(--bg)] px-1.5 text-xs leading-5 text-[var(--text-2)] sm:inline-flex">
				/
			</span>
		{/if}
	</form>

	<!-- Autocomplete Dropdown -->
	{#if isOpen}
		<div
			class="absolute top-full z-50 mt-1.5 max-h-[min(440px,calc(100dvh-5rem))] w-full overflow-y-auto rounded-[6px] border border-[var(--border)] bg-[var(--bg)]"
		>
			<!-- Video suggestions -->
			{#if videos.length > 0}
				<div class="p-1.5">
					<div class="flex items-center gap-1.5 px-2.5 py-1 text-xs font-medium text-[var(--text-2)]">
						<Film class="h-3.5 w-3.5" />
						<span>Videos</span>
					</div>
					{#each videos as video, idx}
						<button
							type="button"
							class="flex w-full cursor-pointer items-center gap-2.5 rounded-[6px] px-2.5 py-1.5 text-left transition-colors duration-150 hover:bg-[var(--surface)] {selectedIndex === idx ? 'bg-[var(--surface)] text-[var(--accent)]' : 'text-[var(--text)]'}"
							onclick={() => {
								goto(`/watch/${video.fileId || video.id}`);
								closeDropdown();
							}}
						>
							<VideoThumbnail {video} class="h-8 w-14 shrink-0" />
							<div class="min-w-0 flex-1">
								<p class="truncate text-sm font-medium">{video.title}</p>
								{#if video.uploader_username || video.category}
									<span class="truncate block text-xs text-[var(--text-2)]">
										{[video.uploader_username, video.category].filter(Boolean).join(' · ')}
									</span>
								{/if}
							</div>
						</button>
					{/each}
				</div>
			{/if}

			<!-- User suggestions -->
			{#if users.length > 0}
				<div class="border-t border-[var(--border)] p-1.5">
					<div class="flex items-center gap-1.5 px-2.5 py-1 text-xs font-medium text-[var(--text-2)]">
						<UserIcon class="h-3.5 w-3.5" />
						<span>Channels</span>
					</div>
					{#each users as user, idx}
						{@const userIdx = videos.length + idx}
						<button
							type="button"
							class="flex w-full cursor-pointer items-center gap-2.5 rounded-[6px] px-2.5 py-1.5 text-left transition-colors duration-150 hover:bg-[var(--surface)] {selectedIndex === userIdx ? 'bg-[var(--surface)] text-[var(--accent)]' : 'text-[var(--text)]'}"
							onclick={() => {
								goto(`/profile/${user.username}`);
								closeDropdown();
							}}
						>
							<img
								src={resolveAvatar(user.avatar, user.username)}
								alt={user.username}
								class="h-7 w-7 shrink-0 rounded-full bg-[var(--surface)] object-cover"
							/>
							<div class="min-w-0 flex-1">
								<p class="truncate text-sm font-medium">@{user.username}</p>
							</div>
						</button>
					{/each}
				</div>
			{/if}

			<!-- Full search button row -->
			{#if query.trim()}
				{@const searchRowIdx = videos.length + users.length}
				<div class="border-t border-[var(--border)] p-1.5">
					<button
						type="button"
						class="flex w-full cursor-pointer items-center justify-between rounded-[6px] px-2.5 py-2 text-left text-xs font-medium transition-colors duration-150 hover:bg-[var(--surface)] {selectedIndex === searchRowIdx ? 'bg-[var(--surface)] text-[var(--accent)]' : 'text-[var(--text)]'}"
						onclick={submitSearch}
					>
						<span class="flex items-center gap-2 truncate">
							<Search class="h-3.5 w-3.5 shrink-0 text-[var(--text-2)]" />
							<span>Search for "{query.trim()}"</span>
						</span>
						<ArrowRight class="h-3.5 w-3.5 shrink-0 text-[var(--text-2)]" />
					</button>
				</div>
			{/if}
		</div>
	{/if}
</div>
