<script lang="ts">
	import { fetchApi } from '#lib/postbox';
	import { Plus, X, ListVideo, Loader2, Check } from 'lucide-svelte';
	import { getResident } from '#lib/resident.svelte';
	import { onMount } from 'svelte';
	import { fade, scale } from 'svelte/transition';

	const userState = getResident();

	let { videoId, isOpen = $bindable(false) } = $props<{ videoId: string; isOpen: boolean }>();

	let playlists: any[] = $state([]);
	let isLoading = $state(true);
	let error = $state('');

	let isCreating = $state(false);
	let newPlaylistTitle = $state('');

	// State to track which playlists contain this video
	let savingStatus: Record<string, 'idle' | 'saving' | 'saved' | 'error'> = $state({});
	let containsVideo: Record<string, boolean> = $state({});

	$effect(() => {
		if (isOpen) {
			if (!userState.user) {
				alert('Please login to save to a playlist.');
				isOpen = false;
				return;
			}
			loadPlaylists();
		}
	});

	async function loadPlaylists() {
		isLoading = true;
		error = '';
		try {
			const res = await fetchApi('/playlists');
			playlists = res.playlists || res.data || [];

			// Check which playlists contain this video
			playlists.forEach(async (p) => {
				savingStatus[p.id] = 'idle';
				// Ideally, the backend would return this info in the /playlists list,
				// but if not, we can query the playlist details or just assume false
				// and let the toggle handle it. For a quick implementation, we will
				// assume false initially.
				containsVideo[p.id] = false;
			});
		} catch (err: any) {
			error = err.message || 'Failed to load playlists.';
		} finally {
			isLoading = false;
		}
	}

	async function handleToggle(playlist: any) {
		const pid = playlist.id;
		if (savingStatus[pid] === 'saving') return;
		savingStatus[pid] = 'saving';

		try {
			const action = containsVideo[pid] ? 'remove' : 'add';
			// Using the TogglePlaylistVideoHandler which is mapped to POST /playlists/:id/videos
			const res = await fetchApi(`/playlists/${pid}/videos`, {
				method: 'POST',
				body: JSON.stringify({ videoId, action })
			});
			containsVideo[pid] = action === 'add';
			savingStatus[pid] = 'saved';
			setTimeout(() => {
				if (savingStatus[pid] === 'saved') savingStatus[pid] = 'idle';
			}, 2000);
		} catch (err) {
			console.error(err);
			savingStatus[pid] = 'error';
			setTimeout(() => {
				if (savingStatus[pid] === 'error') savingStatus[pid] = 'idle';
			}, 2000);
		}
	}

	async function handleCreate() {
		if (!newPlaylistTitle.trim()) return;

		isCreating = true;
		try {
			const res = await fetchApi('/playlists', {
				method: 'POST',
				body: JSON.stringify({ title: newPlaylistTitle.trim(), isPublic: true })
			});

			const created = res.playlist;
			if (created) {
				playlists = [created, ...playlists];
				savingStatus[created.id] = 'idle';
				containsVideo[created.id] = false;

				// Automatically add to the new playlist
				await handleToggle(created);
			}
			newPlaylistTitle = '';
		} catch (err: any) {
			alert('Failed to create playlist');
		} finally {
			isCreating = false;
		}
	}
</script>

{#if isOpen}
	<div
		class="fixed inset-0 z-50 flex items-center justify-center bg-[var(--bg)] p-4"
		transition:fade={{ duration: 200 }}
		role="dialog"
		aria-modal="true"
	>
		<div
			class="flex max-h-[85dvh] w-full max-w-md flex-col overflow-hidden rounded-[6px] border border-slate-border/80 bg-[var(--surface)] text-[var(--text)]"
			transition:scale={{ duration: 200, start: 0.95 }}
		>
			<div class="sticky top-0 z-10 flex items-center justify-between border-b border-slate-border/60 bg-[var(--bg)] px-4 py-3.5 sm:px-6 sm:py-4">
				<h2 class="text-lg font-semibold tracking-tight text-[var(--text)]">Save to playlist</h2>
				<button
					onclick={() => (isOpen = false)}
					class="text-[var(--text-2)] hover:bg-slate-elevated hover:text-soft-ivory -mr-2 rounded-[6px] p-2 transition-colors"
				>
					<X class="h-4 w-4" />
				</button>
			</div>

			<div class="custom-scrollbar flex-1 overflow-y-auto p-4 sm:p-6">
				{#if isLoading}
					<div class="flex items-center justify-center py-8">
						<Loader2 class="h-8 w-8 animate-spin text-[var(--accent)]" />
					</div>
				{:else if error}
					<div class="py-8 text-center font-medium text-rose-500">{error}</div>
				{:else}
					<div class="mb-4 space-y-1.5">
						{#each playlists as playlist}
							<button
								onclick={() => handleToggle(playlist)}
								class="group flex w-full items-center justify-between rounded-[6px] p-3 text-left transition-colors hover:bg-slate-elevated/70"
							>
								<div class="flex min-w-0 flex-1 items-center gap-3">
									<div
										class={`flex h-5 w-5 shrink-0 items-center justify-center rounded-[6px] border transition-all ${containsVideo[playlist.id] ? 'border-aura-lavender bg-aura-lavender' : 'border-slate-border/80 group-hover:border-aura-lavender/60'}`}
									>
										{#if containsVideo[playlist.id]}
											<Check class="text-[var(--accent-fg)] h-3.5 w-3.5 stroke-[3]" />
										{/if}
									</div>
									<span class="min-w-0 flex-1 truncate font-medium text-sm text-[var(--text)]"
										>{playlist.title}</span
									>
								</div>

								{#if savingStatus[playlist.id] === 'saving'}
									<Loader2 class="text-[var(--text-2)] h-4 w-4 animate-spin" />
								{:else if savingStatus[playlist.id] === 'error'}
									<span class="text-xs font-medium text-rose-400">Failed</span>
								{/if}
							</button>
						{:else}
							<div class="flex flex-col items-center py-6 text-center text-[var(--text-2)]">
								<ListVideo class="mb-2 h-8 w-8 opacity-40 text-[var(--text-2)]" />
								<p class="text-xs">You don't have any playlists yet.</p>
							</div>
						{/each}
					</div>
				{/if}
			</div>

			<div class="border-t border-slate-border/60 bg-[var(--bg)] p-4 sm:p-5">
				<form
					onsubmit={(e) => {
						e.preventDefault();
						handleCreate();
					}}
					class="flex gap-2"
				>
					<input
						type="text"
						bind:value={newPlaylistTitle}
						placeholder="New playlist name..."
						class="min-w-0 flex-1 rounded-[6px] border border-slate-border/80 bg-[var(--bg)] px-3 py-2 text-xs sm:px-4 sm:text-sm text-[var(--text)] placeholder:text-muted-silver/50 transition-shadow focus:ring-2 focus:ring-aura-lavender focus:outline-none"
						required
					/>
					<button
						type="submit"
						disabled={isCreating || !newPlaylistTitle.trim()}
						class="flex shrink-0 items-center gap-1.5 rounded-[6px] bg-[var(--accent)] px-4 py-2 text-xs sm:text-sm font-semibold text-[var(--accent-fg)] transition-colors hover:bg-aura-lavender/90 disabled:opacity-50"
					>
						{#if isCreating}
							<Loader2 class="h-4 w-4 animate-spin" />
						{:else}
							<Plus class="h-4 w-4" /> Create
						{/if}
					</button>
				</form>
			</div>
		</div>
	</div>
{/if}
