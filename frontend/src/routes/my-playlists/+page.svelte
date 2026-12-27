<script lang="ts">
	import { fetchApi } from '#lib/postbox';
	import VideoThumbnail from '#lib/components/StampFrame.svelte';
	import { ListVideo, Plus, Trash2 } from 'lucide-svelte';
	import { createQuery, createMutation, useQueryClient } from '@tanstack/svelte-query';
	import { Skeleton } from '#lib/components/ui/skeleton';
	import { Button } from '#lib/components/ui/button';
	import { Input } from '#lib/components/ui/input';

	const queryClient = useQueryClient();

	let isCreating = $state(false);
	let newPlaylistName = $state('');

	const playlistsQuery = createQuery(
		() => ({
			queryKey: ['playlists'],
			queryFn: async () => {
				const res = await fetchApi('/playlists');
				return res.playlists || res.data || [];
			}
		}),
		() => queryClient
	);

	const createPlaylistMutation = createMutation(
		() => ({
			mutationFn: async (title: string) => {
				return await fetchApi('/playlists', {
					method: 'POST',
					body: JSON.stringify({ title, description: '', visibility: 'public' })
				});
			},
			onSuccess: () => {
				isCreating = false;
				newPlaylistName = '';
				queryClient.invalidateQueries({ queryKey: ['playlists'] });
			}
		}),
		() => queryClient
	);

	const deletePlaylistMutation = createMutation(
		() => ({
			mutationFn: async (id: string) => await fetchApi(`/playlists/${id}`, { method: 'DELETE' }),
			onSuccess: () => queryClient.invalidateQueries({ queryKey: ['playlists'] })
		}),
		() => queryClient
	);

	function handleCreate() {
		if (!newPlaylistName.trim()) return;
		createPlaylistMutation.mutate(newPlaylistName.trim());
	}

	function handleDelete(e: Event, id: string) {
		e.preventDefault();
		e.stopPropagation();
		if (confirm('Delete this playlist?')) deletePlaylistMutation.mutate(id);
	}
</script>

<svelte:head>
	<title>Playlists - Aurahub</title>
</svelte:head>

<div class="space-y-5 pb-8">
	<div class="flex items-center justify-between gap-3 border-b border-[var(--border)] pb-3">
		<div>
			<h1 class="text-xl font-semibold text-[var(--text)]">Playlists</h1>
			<p class="mt-0.5 text-xs text-[var(--text-2)]">Your video collections</p>
		</div>
		<Button size="sm" onclick={() => (isCreating = !isCreating)}>
			<Plus class="h-3.5 w-3.5" />
			New playlist
		</Button>
	</div>

	{#if isCreating}
		<form
			onsubmit={(e) => {
				e.preventDefault();
				handleCreate();
			}}
			class="flex flex-col gap-2 rounded-[6px] border border-[var(--border)] bg-[var(--surface)] p-3 sm:flex-row"
		>
			<Input
				type="text"
				bind:value={newPlaylistName}
				placeholder="Playlist title"
				disabled={createPlaylistMutation.isPending}
				class="flex-1"
			/>
			<div class="flex justify-end gap-2">
				<Button variant="outline" size="sm" onclick={() => (isCreating = false)} disabled={createPlaylistMutation.isPending}>
					Cancel
				</Button>
				<Button type="submit" size="sm" disabled={!newPlaylistName.trim() || createPlaylistMutation.isPending}>
					Create
				</Button>
			</div>
		</form>
	{/if}

	{#if playlistsQuery.isPending}
		<div class="grid grid-cols-1 gap-x-4 gap-y-6 sm:grid-cols-2 lg:grid-cols-3 xl:grid-cols-4" aria-busy="true">
			{#each Array(4) as _}
				<div class="flex flex-col gap-2">
					<Skeleton class="aspect-video w-full" />
					<Skeleton class="h-3.5 w-3/4" />
					<Skeleton class="h-3 w-1/3" />
				</div>
			{/each}
		</div>
	{:else if playlistsQuery.isError}
		<div class="max-w-lg border-y border-[var(--border)] py-8" role="alert">
			<h2 class="text-base font-semibold text-[var(--danger)]">Could not load playlists</h2>
			<p class="mt-1 text-sm text-[var(--text-2)]">{playlistsQuery.error.message}</p>
			<Button variant="outline" size="sm" class="mt-3" onclick={() => playlistsQuery.refetch()}>Retry</Button>
		</div>
	{:else if !playlistsQuery.data || playlistsQuery.data.length === 0}
		<div class="max-w-lg border-y border-[var(--border)] py-8">
			<h2 class="text-base font-semibold text-[var(--text)]">No playlists yet</h2>
			<p class="mt-1 text-sm text-[var(--text-2)]">Create a playlist to group videos.</p>
			<Button size="sm" class="mt-3" onclick={() => (isCreating = true)}>New playlist</Button>
		</div>
	{:else}
		<div class="grid grid-cols-1 gap-x-4 gap-y-6 sm:grid-cols-2 lg:grid-cols-3 xl:grid-cols-4">
			{#each playlistsQuery.data as playlist (playlist.id)}
				<a href={`/playlist/${playlist.id}`} class="group relative flex min-w-0 flex-col gap-2 rounded-[6px]">
					<div class="relative aspect-video w-full overflow-hidden rounded-[6px] bg-[var(--surface)]">
						{#if playlist.thumbnail}
							<img src={playlist.thumbnail} alt={playlist.title} class="h-full w-full object-cover" />
						{:else if playlist.firstVideoId}
							<VideoThumbnail
								video={{ id: playlist.firstVideoId, fileId: playlist.firstVideoId, title: playlist.title }}
								class="h-full w-full"
							/>
						{:else}
							<div class="flex h-full w-full items-center justify-center text-[var(--text-2)]">
								<ListVideo class="h-6 w-6" />
							</div>
						{/if}
						<span class="absolute right-1.5 bottom-1.5 rounded-[6px] bg-[#121416]/85 px-1.5 py-0.5 text-xs font-medium tabular-nums text-[#eceef0]">
							{playlist.videoCount || playlist.videos?.length || 0} videos
						</span>
					</div>
					<div class="flex items-start justify-between gap-2 min-w-0">
						<div class="min-w-0 flex-1">
							<h3 class="truncate text-sm font-semibold text-[var(--text)] transition-colors duration-150 group-hover:text-[var(--accent)]" title={playlist.title}>
								{playlist.title}
							</h3>
							<p class="text-xs text-[var(--text-2)]">
								{playlist.visibility === 'private' ? 'Private' : 'Public'}
							</p>
						</div>
						<Button
							variant="ghost"
							size="icon-xs"
							class="text-[var(--text-2)] hover:text-[var(--danger)]"
							onclick={(e: MouseEvent) => handleDelete(e, playlist.id)}
							title="Delete playlist"
							aria-label="Delete playlist"
						>
							<Trash2 class="h-3.5 w-3.5" />
						</Button>
					</div>
				</a>
			{/each}
		</div>
	{/if}
</div>
