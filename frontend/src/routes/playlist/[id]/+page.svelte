<script lang="ts">
	import { page } from '$app/state';
	import { fetchApi } from '#lib/postbox';
	import { resolveAvatar } from '#lib/avatar';
	import { getFallbackThumbnailUrl } from '#lib/postcards';
	import VideoThumbnail from '#lib/components/StampFrame.svelte';
	import TmdbCard from '#lib/components/TmdbCard.svelte';
	import { Trash2, Edit2, Check, X, Play, Share2, Globe, Lock } from 'lucide-svelte';
	import { getResident } from '#lib/resident.svelte';
	import { getContentMode } from '#lib/gatekeeper.svelte';
	import { createQuery, createMutation, useQueryClient } from '@tanstack/svelte-query';

	const userState = getResident();
	const contentModeState = getContentMode();
	import { Skeleton } from '#lib/components/ui/skeleton';
	import { Button } from '#lib/components/ui/button';
	import { Input } from '#lib/components/ui/input';

	let { data } = $props();

	const queryClient = useQueryClient();

	let id = $derived(page.params.id);
	let isEditing = $state(false);
	let editName = $state('');
	let copied = $state(false);

	const playlistQuery = createQuery(
		() => {
			const matchesSsr = !!data.playlist && data.playlist.id === id;
			return {
				queryKey: ['playlist', id],
				queryFn: async () => {
					const res = await fetchApi(`/playlists/${id}`);
					const playlist = res.playlist || res;
					if (res.videos) playlist.videos = res.videos;
					editName = playlist.title;
					return playlist;
				},
				initialData: matchesSsr ? data.playlist : undefined
			};
		},
		() => queryClient
	);

	let activePlaylist = $derived(playlistQuery.data ?? data.playlist);

	const updateTitleMutation = createMutation(
		() => ({
			mutationFn: async (title: string) => {
				return await fetchApi(`/playlists/${id}`, {
					method: 'PUT',
					body: JSON.stringify({ title })
				});
			},
			onSuccess: (_, newTitle) => {
				isEditing = false;
				queryClient.setQueryData(['playlist', id], (old: any) => ({ ...old, title: newTitle }));
			}
		}),
		() => queryClient
	);

	const togglePrivacyMutation = createMutation(
		() => ({
			mutationFn: async () => {
				const current = queryClient.getQueryData(['playlist', id]) as any;
				return await fetchApi(`/playlists/${id}`, {
					method: 'PUT',
					body: JSON.stringify({ isPublic: !current.isPublic, title: current.title })
				});
			},
			onSuccess: () => {
				queryClient.setQueryData(['playlist', id], (old: any) => ({
					...old,
					isPublic: !old.isPublic
				}));
			}
		}),
		() => queryClient
	);

	const removeVideoMutation = createMutation(
		() => ({
			mutationFn: async (videoId: string | number) => {
				return await fetchApi(`/playlists/${id}/videos`, {
					method: 'POST',
					body: JSON.stringify({ videoId, action: 'remove' })
				});
			},
			onSuccess: (_, videoId) => {
				queryClient.setQueryData(['playlist', id], (old: any) => ({
					...old,
					videos: old.videos.filter((v: any) => v.id !== videoId && v.fileId !== videoId)
				}));
			}
		}),
		() => queryClient
	);

	async function saveEdit() {
		if (!editName.trim()) return;
		updateTitleMutation.mutate(editName.trim());
	}

	function handleShare() {
		navigator.clipboard?.writeText(window.location.href).catch(() => {});
		copied = true;
		setTimeout(() => (copied = false), 2000);
	}

	function formatDuration(seconds: number) {
		if (!seconds) return '';
		const m = Math.floor(seconds / 60);
		const s = Math.floor(seconds % 60);
		return `${m}:${s.toString().padStart(2, '0')}`;
	}
</script>

<svelte:head>
	<title>{activePlaylist ? activePlaylist.title : 'Playlist'} - Aurahub</title>
	{#if activePlaylist}
		{@const desc = `${activePlaylist.videos?.length || 0} videos on Aurahub`}
		<meta name="description" content={desc} />
		<meta property="og:title" content={activePlaylist.title} />
		<meta property="og:description" content={desc} />
		<meta property="og:type" content="website" />
		{#if activePlaylist.videos?.[0]?.thumbnailUrl}
			<meta property="og:image" content={activePlaylist.videos[0].thumbnailUrl} />
		{/if}
	{/if}
</svelte:head>

<div class="pb-8">
	{#if playlistQuery.isPending}
		<div class="grid grid-cols-1 gap-6 lg:grid-cols-[320px_minmax(0,1fr)]" aria-busy="true">
			<div class="space-y-3">
				<Skeleton class="aspect-video w-full" />
				<Skeleton class="h-6 w-2/3" />
				<Skeleton class="h-4 w-1/3" />
				<Skeleton class="h-9 w-full" />
			</div>
			<div class="space-y-3">
				{#each Array(4) as _}
					<div class="flex gap-3">
						<Skeleton class="aspect-video w-36 shrink-0" />
						<div class="flex-1 space-y-2">
							<Skeleton class="h-4 w-3/4" />
							<Skeleton class="h-3 w-1/3" />
						</div>
					</div>
				{/each}
			</div>
		</div>
	{:else if playlistQuery.isError || !playlistQuery.data}
		<div class="max-w-lg border-y border-[var(--border)] py-8" role="alert">
			<h2 class="text-base font-semibold text-[var(--danger)]">Playlist not found</h2>
			<p class="mt-1 text-sm text-[var(--text-2)]">{playlistQuery.error?.message || 'Could not load playlist.'}</p>
			<Button variant="outline" size="sm" class="mt-3" onclick={() => playlistQuery.refetch()}>Retry</Button>
		</div>
	{:else}
		{@const isOwner = userState.user?.id === playlistQuery.data.ownerId || userState.user?.id === playlistQuery.data.userId}
		{@const tmdbCover = !contentModeState.isAdult
			? playlistQuery.data.tmdb?.backdropUrl || playlistQuery.data.tmdb?.posterUrl
			: null}
		{@const coverUrl = playlistQuery.data.videos?.[0]?.thumbnailUrl || tmdbCover}
		<div class="grid grid-cols-1 gap-6 lg:grid-cols-[320px_minmax(0,1fr)]">
			<!-- Playlist info sidebar -->
			<div class="space-y-4 lg:sticky lg:top-20 lg:self-start">
				<div class="relative aspect-video w-full overflow-hidden rounded-[6px] bg-[var(--surface)]">
					{#if coverUrl}
						<img
							src={coverUrl}
							alt={playlistQuery.data.title}
							class="h-full w-full object-cover"
						/>
					{:else if playlistQuery.data.videos && playlistQuery.data.videos.length > 0}
						<img
							src={getFallbackThumbnailUrl(
								playlistQuery.data.videos[0].fileId || playlistQuery.data.videos[0].id,
								playlistQuery.data.videos[0].title,
								playlistQuery.data.videos[0].category
							)}
							alt={playlistQuery.data.title}
							class="h-full w-full object-cover"
						/>
					{:else}
						<div class="flex h-full w-full items-center justify-center text-[var(--text-2)]">
							<Play class="h-6 w-6" />
						</div>
					{/if}
				</div>

				{#if isEditing}
					<div class="space-y-2">
						<Input
							type="text"
							bind:value={editName}
							disabled={updateTitleMutation.isPending}
						/>
						<div class="flex justify-end gap-1.5">
							<Button
								variant="outline"
								size="sm"
								onclick={() => {
									isEditing = false;
									editName = playlistQuery.data.title;
								}}
								disabled={updateTitleMutation.isPending}
							>
								<X class="h-3.5 w-3.5" />
								Cancel
							</Button>
							<Button size="sm" onclick={saveEdit} disabled={updateTitleMutation.isPending}>
								<Check class="h-3.5 w-3.5" />
								Save
							</Button>
						</div>
					</div>
				{:else}
					<div class="flex items-start justify-between gap-2">
						<h1 class="min-w-0 text-xl font-semibold leading-snug text-[var(--text)]">
							{playlistQuery.data.title}
						</h1>
						{#if isOwner}
							<Button
								variant="ghost"
								size="icon-xs"
								onclick={() => {
									editName = playlistQuery.data.title;
									isEditing = true;
								}}
								title="Rename playlist"
								aria-label="Rename playlist"
							>
								<Edit2 class="h-3.5 w-3.5" />
							</Button>
						{/if}
					</div>
				{/if}

				<div class="text-xs text-[var(--text-2)]">
					<p class="font-medium text-[var(--text)]">{playlistQuery.data.user?.username || 'Unknown'}</p>
					<p class="mt-0.5 tabular-nums">
						{playlistQuery.data.videos?.length || 0} videos · {playlistQuery.data.isPublic ? 'Public' : 'Private'}
					</p>
				</div>

				<div class="flex flex-col gap-2">
					{#if playlistQuery.data.videos && playlistQuery.data.videos.length > 0}
						<Button
							href={`/watch/${playlistQuery.data.videos[0].fileId || playlistQuery.data.videos[0].id}?list=${playlistQuery.data.id}`}
							class="w-full"
						>
							<Play class="h-4 w-4 fill-current" />
							Play all
						</Button>
					{/if}
					<div class="flex gap-2">
						<Button variant="outline" size="sm" class="flex-1" onclick={handleShare}>
							{#if copied}
								<Check class="h-3.5 w-3.5 text-[var(--accent)]" />
								Copied
							{:else}
								<Share2 class="h-3.5 w-3.5" />
								Share
							{/if}
						</Button>
						{#if isOwner}
							<Button
								variant="outline"
								size="sm"
								class="flex-1"
								onclick={() => togglePrivacyMutation.mutate()}
								disabled={togglePrivacyMutation.isPending}
							>
								{#if playlistQuery.data.isPublic}
									<Globe class="h-3.5 w-3.5" />
									Public
								{:else}
									<Lock class="h-3.5 w-3.5" />
									Private
								{/if}
							</Button>
						{/if}
					</div>
				</div>
			</div>

			<!-- Video rows -->
			<div class="min-w-0 space-y-4">
				{#if playlistQuery.data.tmdb && !contentModeState.isAdult}
					<TmdbCard tmdb={playlistQuery.data.tmdb} compact />
				{/if}
				{#if !playlistQuery.data.videos || playlistQuery.data.videos.length === 0}
					<div class="border-y border-[var(--border)] py-8">
						<p class="text-sm text-[var(--text-2)]">No videos in this playlist yet.</p>
					</div>
				{:else}
					<div class="divide-y divide-[var(--border)] border-t border-[var(--border)]">
						{#each playlistQuery.data.videos as video, i (video.id || video.fileId)}
							{@const uname = video.uploader?.username || video.uploader_username || 'Unknown'}
							{@const avatar = resolveAvatar(video.uploader?.avatar || video.uploader_avatar, uname)}
							<div class="group flex min-w-0 items-center gap-2 py-3 sm:gap-3">
								<span class="hidden w-5 shrink-0 text-center text-xs tabular-nums text-[var(--text-2)] sm:inline-block">{i + 1}</span>
								<a
									href={`/watch/${video.fileId || video.id}?list=${playlistQuery.data.id}`}
									class="flex min-w-0 flex-1 items-start gap-2.5 sm:gap-3"
								>
									<VideoThumbnail {video} class="aspect-video w-24 shrink-0 sm:w-40">
										{#if video.duration}
											<span class="absolute right-1 bottom-1 rounded-[6px] bg-[#121416]/85 px-1.5 py-0.5 text-xs font-medium leading-4 tabular-nums text-[#eceef0]">
												{formatDuration(video.duration)}
											</span>
										{/if}
									</VideoThumbnail>
									<div class="min-w-0 flex-1">
										<h3 class="line-clamp-2 text-sm font-semibold leading-snug text-[var(--text)] transition-colors duration-150 group-hover:text-[var(--accent)]" title={video.title}>
											{video.title}
										</h3>
										<div class="mt-1 flex items-center gap-1.5 text-xs tabular-nums text-[var(--text-2)]">
											<img src={avatar} alt={uname} loading="lazy" class="h-4 w-4 shrink-0 rounded-full object-cover" />
											<span class="truncate">{uname} · {video.views || 0} views</span>
										</div>
									</div>
								</a>
								{#if isOwner}
									<Button
										variant="ghost"
										size="icon-xs"
										onclick={() => removeVideoMutation.mutate(video.id || video.fileId)}
										class="shrink-0 text-[var(--text-2)] hover:text-[var(--danger)]"
										title="Remove from playlist"
										aria-label="Remove from playlist"
									>
										<Trash2 class="h-3.5 w-3.5" />
									</Button>
								{/if}
							</div>
						{/each}
					</div>
				{/if}
			</div>
		</div>
	{/if}
</div>
