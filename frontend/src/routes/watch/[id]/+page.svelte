<script lang="ts">
	import { page } from '$app/state';
	import { goto, afterNavigate, pushState } from '$app/navigation';
	import { onMount, onDestroy } from 'svelte';
	import { fetchApi } from '#lib/postbox';
	import { resolveAvatar } from '#lib/avatar';
	import { getResident } from '#lib/resident.svelte';
	import { getContentMode } from '#lib/gatekeeper.svelte';
	import { getMiniPlayer } from '#lib/player.svelte';

	const userState = getResident();
	const contentModeState = getContentMode();
	const miniPlayer = getMiniPlayer();
	import {
		ThumbsUp,
		Share2,
		ListPlus,
		ShieldAlert,
		Tv,
		Minimize2,
		AlertOctagon,
		Check
	} from 'lucide-svelte';
	import SaveToPlaylistModal from '#lib/components/PocketShelf.svelte';
	import WatchComments from '#lib/components/ChatterBox.svelte';
	import WatchSidebar from '#lib/components/UpNextRail.svelte';
	import TmdbCard from '#lib/components/TmdbCard.svelte';
	import { Skeleton } from '#lib/components/ui/skeleton';
	import { Button } from '#lib/components/ui/button';

	import { createQuery, createMutation, useQueryClient } from '@tanstack/svelte-query';

	const queryClient = useQueryClient();

	let { data } = $props();

	let videoId = $derived(page.params.id);
	let playlistId = $derived(page.url.searchParams.get('list'));
	let isTheaterMode = $state(false);
	let copied = $state(false);
	let lastTrackedVideoId = '';
	let playerSlot = $state<HTMLDivElement | null>(null);

	function toggleTheaterMode() {
		isTheaterMode = !isTheaterMode;
		try {
			localStorage.setItem('aurahub_theater_mode', String(isTheaterMode));
		} catch {}
	}

	function handleKeyDown(e: KeyboardEvent) {
		const target = e.target as HTMLElement | null;
		if (
			target &&
			(target.tagName === 'INPUT' || target.tagName === 'TEXTAREA' || target.isContentEditable)
		) {
			return;
		}
		if (e.key === 't' || e.key === 'T') {
			e.preventDefault();
			toggleTheaterMode();
		}
	}

	onMount(() => {
		contentModeState.init();
		try {
			if (localStorage.getItem('aurahub_theater_mode') === 'true') isTheaterMode = true;
		} catch {}
		window.addEventListener('keydown', handleKeyDown);
		return () => window.removeEventListener('keydown', handleKeyDown);
	});

	const systemStatusQuery = createQuery(
		() => ({
			queryKey: ['system', 'status'],
			queryFn: async () => await fetchApi('/system/status'),
			refetchInterval: 12000
		}),
		() => queryClient
	);

	let isPlaybackFrozen = $derived(
		!!(systemStatusQuery.data?.freeze_streaming || systemStatusQuery.data?.freezeStreaming)
	);

	const videoQuery = createQuery(
		() => {
			const matchesSsr =
				!!data.video && (data.video.fileId === videoId || data.video.id === videoId);
			return {
				queryKey: ['video', videoId],
				queryFn: async () => await fetchApi(`/videos/${videoId}`),
				initialData: matchesSsr ? data.video : undefined
			};
		},
		() => queryClient
	);

	// Track views strictly client-side after real navigation so link preloading never inflates counts.
	afterNavigate(() => {
		const idToTrack = activeVideo?.id || activeVideo?.fileId || videoId;
		if (!idToTrack || lastTrackedVideoId === idToTrack) return;
		lastTrackedVideoId = idToTrack;
		fetchApi(`/videos/${idToTrack}/view`, { method: 'POST' }).catch(console.error);
	});

	let activeVideo = $derived(videoQuery.data ?? data.video);
	let isSaveModalOpen = $derived(
		!!activeVideo?.id && page.state.saveToPlaylistVideoId === activeVideo.id
	);

	function openSaveModal() {
		if (!activeVideo?.id) return;
		pushState('', { ...page.state, saveToPlaylistVideoId: activeVideo.id });
	}

	function closeSaveModal() {
		if (page.state.saveToPlaylistVideoId) history.back();
	}

	let uploaderUsername = $derived(activeVideo?.uploader?.username);
	const uploaderQuery = createQuery(
		() => ({
			queryKey: ['profile', uploaderUsername],
			queryFn: async () => await fetchApi(`/users/profile/${uploaderUsername}`),
			enabled: !!uploaderUsername && activeVideo?.uploader?.subscribersCount === undefined
		}),
		() => queryClient
	);

	let subscriberCount = $derived(
		uploaderQuery.data?.user?.subscriberCount ?? activeVideo?.uploader?.subscribersCount ?? 0
	);
	let isSubscribed = $derived(
		uploaderQuery.data?.user?.isSubscribed ?? activeVideo?.uploader?.isSubscribed ?? false
	);

	let embedUrl = $derived.by(() => {
		const video = activeVideo;
		if (!video) return '';
		const fileId =
			video.fileId || video.streamtapeUrl?.match(/streamtape\.com\/(?:v|e)\/([A-Za-z0-9_-]+)/)?.[1];
		if (fileId) return `https://streamtape.com/e/${fileId}/`;
		if (video.streamtapeUrl) return video.streamtapeUrl.replace('streamtape.com/v/', 'streamtape.com/e/');
		return '';
	});

	let canPlay = $derived(
		!!activeVideo &&
			!!embedUrl &&
			!(activeVideo.isAdult && !contentModeState.isAdult) &&
			!(isPlaybackFrozen && !userState.user?.isAdmin)
	);

	// Keep the single persistent iframe synced with this page's player slot.
	$effect(() => {
		if (!canPlay || !playerSlot || !activeVideo || !embedUrl) {
			if (!canPlay && miniPlayer.track?.videoId === videoId) {
				miniPlayer.close();
			}
			return;
		}
		if (
			miniPlayer.track?.embedUrl !== embedUrl ||
			miniPlayer.track?.videoId !== (videoId || activeVideo.id)
		) {
			miniPlayer.play({
				videoId: videoId || activeVideo.id,
				title: activeVideo.title || 'Video',
				uploader: activeVideo.uploader?.username || '',
				embedUrl,
				playlistId,
				isAdult: !!activeVideo.isAdult
			});
		} else if (miniPlayer.docked) {
			miniPlayer.docked = false;
		}
		miniPlayer.slotEl = playerSlot;
	});

	onDestroy(() => {
		miniPlayer.dock();
	});

	const likeMutation = createMutation(
		() => ({
			mutationFn: async (action: 'like' | 'unlike') => {
				const idToUse = videoQuery.data?.id || videoId;
				return await fetchApi(`/videos/${idToUse}/like?action=${action}`, { method: 'POST' });
			},
			onMutate: async (action) => {
				await queryClient.cancelQueries({ queryKey: ['video', videoId] });
				const previous = queryClient.getQueryData(['video', videoId]);
				queryClient.setQueryData(['video', videoId], (old: any) => {
					if (!old) return old;
					const currentLikes = typeof old.likesCount === 'number' ? old.likesCount : old.likes || 0;
					return {
						...old,
						isLiked: action === 'like',
						likesCount: Math.max(0, currentLikes + (action === 'like' ? 1 : -1))
					};
				});
				return { previous };
			},
			onError: (_err, _vars, context: any) => {
				queryClient.setQueryData(['video', videoId], context?.previous);
			},
			onSuccess: (data) => {
				if (data && (typeof data.likesCount === 'number' || typeof data.likes === 'number')) {
					const count = typeof data.likesCount === 'number' ? data.likesCount : data.likes;
					queryClient.setQueryData(['video', videoId], (old: any) => ({
						...old,
						isLiked: data.isLiked,
						likesCount: count
					}));
				}
			},
			onSettled: () => {
				queryClient.invalidateQueries({ queryKey: ['video', videoId] });
			}
		}),
		() => queryClient
	);

	const subscribeMutation = createMutation(
		() => ({
			mutationFn: async () => await fetchApi(`/users/${uploaderUsername}/subscribe`, { method: 'POST' }),
			onMutate: async () => {
				await queryClient.cancelQueries({ queryKey: ['profile', uploaderUsername] });
				await queryClient.cancelQueries({ queryKey: ['video', videoId] });
				const prevProfile = queryClient.getQueryData(['profile', uploaderUsername]);
				const prevVideo = queryClient.getQueryData(['video', videoId]);
				const nextSubscribed = !isSubscribed;
				const delta = nextSubscribed ? 1 : -1;

				queryClient.setQueryData(['profile', uploaderUsername], (old: any) => {
					if (!old?.user) return old;
					return {
						...old,
						user: {
							...old.user,
							isSubscribed: nextSubscribed,
							subscriberCount: Math.max(0, (old.user.subscriberCount ?? 0) + delta)
						}
					};
				});
				queryClient.setQueryData(['video', videoId], (old: any) => {
					if (!old?.uploader) return old;
					return {
						...old,
						uploader: {
							...old.uploader,
							isSubscribed: nextSubscribed,
							subscribersCount: Math.max(0, (old.uploader.subscribersCount ?? 0) + delta)
						}
					};
				});
				return { prevProfile, prevVideo };
			},
			onError: (_err, _vars, context: any) => {
				if (context?.prevProfile !== undefined) {
					queryClient.setQueryData(['profile', uploaderUsername], context.prevProfile);
				}
				if (context?.prevVideo !== undefined) {
					queryClient.setQueryData(['video', videoId], context.prevVideo);
				}
			},
			onSettled: () => {
				queryClient.invalidateQueries({ queryKey: ['profile', uploaderUsername] });
				queryClient.invalidateQueries({ queryKey: ['video', videoId] });
			}
		}),
		() => queryClient
	);

	function handleLike() {
		if (!userState.user) return void goto('/login');
		likeMutation.mutate(videoQuery.data?.isLiked ? 'unlike' : 'like');
	}

	function handleSubscribe() {
		if (!userState.user) return void goto('/login');
		subscribeMutation.mutate();
	}

	function handleShare() {
		navigator.clipboard?.writeText(window.location.href).catch(() => {});
		copied = true;
		setTimeout(() => (copied = false), 2000);
	}

	function formatTimeAgo(dateString: string) {
		if (!dateString) return '';
		const seconds = Math.floor((Date.now() - new Date(dateString).getTime()) / 1000);
		if (seconds < 60) return 'just now';
		const mins = Math.floor(seconds / 60);
		if (mins < 60) return `${mins}m ago`;
		const hrs = Math.floor(mins / 60);
		if (hrs < 24) return `${hrs}h ago`;
		const days = Math.floor(hrs / 24);
		if (days < 30) return `${days}d ago`;
		const months = Math.floor(days / 30);
		if (months < 12) return `${months}mo ago`;
		return `${Math.floor(months / 12)}y ago`;
	}

	function formatCount(n: number) {
		const val = n || 0;
		return new Intl.NumberFormat().format(val);
	}
</script>

<svelte:head>
	<title>{activeVideo ? `${activeVideo.title} - Aurahub` : 'Watch - Aurahub'}</title>
	{#if activeVideo}
		{@const ogDescription = (activeVideo.description || `Watch ${activeVideo.title} on Aurahub`).slice(0, 160)}
		<meta name="description" content={ogDescription} />
		<meta property="og:title" content={activeVideo.title} />
		<meta property="og:description" content={ogDescription} />
		<meta property="og:type" content="video.other" />
		{#if activeVideo.thumbnailUrl}
			<meta property="og:image" content={activeVideo.thumbnailUrl} />
			<meta name="twitter:image" content={activeVideo.thumbnailUrl} />
		{/if}
		<meta name="twitter:card" content="summary_large_image" />
		<meta name="twitter:title" content={activeVideo.title} />
		<meta name="twitter:description" content={ogDescription} />
	{/if}
</svelte:head>

<div class="mx-auto w-full space-y-6 pb-8 {isTheaterMode ? 'max-w-[1440px]' : 'max-w-5xl'}">
	<!-- Primary column -->
	<div class="min-w-0 space-y-4">
		<!-- Player -->
		<div>
			{#if videoQuery.isPending}
				<Skeleton class="w-full {isTheaterMode ? 'h-[55dvh] lg:h-[75dvh]' : 'aspect-video'}" />
			{:else if videoQuery.isError}
				<div class="flex aspect-video w-full flex-col items-center justify-center rounded-[6px] border border-[var(--border)] bg-[var(--surface)] p-6 text-center" role="alert">
					<h2 class="text-base font-semibold text-[var(--danger)]">Video unavailable</h2>
					<p class="mt-1 max-w-md text-sm text-[var(--text-2)]">
						{videoQuery.error.message || 'Failed to load video.'}
					</p>
					<div class="mt-3 flex gap-2">
						<Button variant="outline" size="sm" onclick={() => videoQuery.refetch()}>Retry</Button>
						<Button variant="outline" size="sm" href="/">Back to home</Button>
					</div>
				</div>
			{:else if videoQuery.data}
				<div
					class="relative flex w-full items-center justify-center overflow-hidden rounded-[6px] bg-[#0a0b0d] {isTheaterMode
						? 'h-[55dvh] sm:h-[65dvh] lg:h-[76dvh] max-h-[840px]'
						: 'aspect-video'}"
				>
					{#if videoQuery.data.isAdult && !contentModeState.isAdult}
						<div class="flex max-w-md flex-col items-center p-6 text-center text-[#eceef0]">
							<ShieldAlert class="mb-3 h-7 w-7 text-[#9ba3ab]" />
							<h2 class="text-base font-semibold">18+ content</h2>
							<p class="mt-1.5 text-sm text-[#9ba3ab]">
								{#if userState.user?.showAdultContent}
									Switch to 18+ mode to watch this video.
								{:else}
									Enable 18+ content in Settings to watch this video.
								{/if}
							</p>
							<div class="mt-4 flex flex-wrap justify-center gap-2">
								<Button variant="outline" size="sm" onclick={() => goto('/')}>Back to home</Button>
								{#if userState.user?.showAdultContent}
									<Button size="sm" onclick={() => contentModeState.setMode(true)}>Switch to 18+</Button>
								{:else}
									<Button size="sm" onclick={() => goto('/profile')}>Open settings</Button>
								{/if}
							</div>
						</div>
					{:else if isPlaybackFrozen && !userState.user?.isAdmin}
						<div class="flex max-w-md flex-col items-center p-6 text-center text-[#eceef0]">
							<AlertOctagon class="mb-3 h-7 w-7 text-[#9ba3ab]" />
							<h2 class="text-base font-semibold">Playback paused</h2>
							<p class="mt-1.5 text-sm text-[#9ba3ab]">
								Video streaming is temporarily suspended. Metadata and comments remain available.
							</p>
							<Button variant="outline" size="sm" class="mt-4" onclick={() => goto('/')}>Back to home</Button>
						</div>
					{:else if embedUrl}
						{#if isPlaybackFrozen && userState.user?.isAdmin}
							<div class="absolute top-2 left-2 z-30 rounded-[6px] bg-[#121416]/90 px-2 py-1 text-xs font-medium text-[#7c9dff]">
								Admin bypass active
							</div>
						{/if}
						<div bind:this={playerSlot} class="h-full w-full"></div>
					{:else}
						<div class="flex flex-col items-center p-6 text-center text-[#eceef0]">
							<Tv class="mb-2 h-6 w-6 text-[#9ba3ab]" />
							<h2 class="text-base font-semibold">Video is still processing</h2>
							<p class="mt-1 max-w-sm text-sm text-[#9ba3ab]">
								The stream is being prepared. Check back shortly.
							</p>
						</div>
					{/if}
				</div>
			{/if}
		</div>

		<!-- Title, channel, actions, description, comments -->
		<div class="min-w-0 space-y-4">
			{#if videoQuery.isPending}
				<div class="space-y-3">
					<Skeleton class="h-6 w-3/4" />
					<div class="flex items-center gap-3 border-b border-[var(--border)] pb-4">
						<Skeleton class="h-9 w-9 rounded-full" />
						<div class="space-y-1.5">
							<Skeleton class="h-3.5 w-32" />
							<Skeleton class="h-3 w-20" />
						</div>
						<Skeleton class="ml-2 h-8 w-24" />
					</div>
					<Skeleton class="h-20 w-full" />
				</div>
			{:else if videoQuery.data}
				<div class="space-y-3">
					<div class="flex items-start gap-2 min-w-0">
						<h1 class="min-w-0 flex-1 text-xl font-semibold leading-snug tracking-tight text-[var(--text)]">
							{videoQuery.data.title}
						</h1>
						{#if videoQuery.data.isAdult}
							<span class="mt-1 shrink-0 rounded-[6px] border border-[var(--border)] bg-[var(--surface)] px-1.5 py-0.5 text-xs font-medium tabular-nums text-[var(--text-2)]">
								18+
							</span>
						{/if}
					</div>

					<div class="flex flex-col gap-3 border-b border-[var(--border)] pb-4 sm:flex-row sm:items-center sm:justify-between">
						<div class="flex flex-wrap items-center gap-3 min-w-0">
							<a href={`/profile/${videoQuery.data.uploader.username}`} class="shrink-0">
								<img
									src={resolveAvatar(
										videoQuery.data.uploader.avatar,
										videoQuery.data.uploader.username
									)}
									alt={videoQuery.data.uploader.username}
									class="h-9 w-9 rounded-full border border-[var(--border)] object-cover"
								/>
							</a>
							<div class="min-w-0 flex-1 sm:flex-initial">
								<a
									href={`/profile/${videoQuery.data.uploader.username}`}
									class="block truncate text-sm font-semibold text-[var(--text)] hover:text-[var(--accent)]"
								>
									{videoQuery.data.uploader.username}
								</a>
								<span class="text-xs tabular-nums text-[var(--text-2)]">
									{formatCount(subscriberCount)} subscribers
								</span>
							</div>
							<Button
								variant={isSubscribed ? 'secondary' : 'default'}
								size="sm"
								class="ml-1 shrink-0"
								onclick={handleSubscribe}
								disabled={subscribeMutation.isPending}
							>
								{isSubscribed ? 'Subscribed' : 'Subscribe'}
							</Button>
						</div>

						<div class="flex flex-wrap items-center gap-2">
							<Button
								variant="outline"
								size="sm"
								class={videoQuery.data.isLiked ? 'border-[var(--accent)] text-[var(--accent)]' : ''}
								onclick={handleLike}
							>
								<ThumbsUp class="h-3.5 w-3.5 {videoQuery.data.isLiked ? 'fill-current' : ''}" />
								<span class="tabular-nums">{formatCount(videoQuery.data.likesCount)}</span>
							</Button>
							<Button variant="outline" size="sm" onclick={handleShare}>
								{#if copied}
									<Check class="h-3.5 w-3.5 text-[var(--accent)]" />
									<span>Copied</span>
								{:else}
									<Share2 class="h-3.5 w-3.5" />
									<span>Share</span>
								{/if}
							</Button>
							<Button variant="outline" size="sm" onclick={openSaveModal}>
								<ListPlus class="h-3.5 w-3.5" />
								<span>Save</span>
							</Button>
							<Button
								variant="outline"
								size="sm"
								class="hidden sm:inline-flex {isTheaterMode ? 'border-[var(--accent)] text-[var(--accent)]' : ''}"
								onclick={toggleTheaterMode}
								title="Toggle theater mode (T)"
							>
								{#if isTheaterMode}
									<Minimize2 class="h-3.5 w-3.5" />
									<span>Default view</span>
								{:else}
									<Tv class="h-3.5 w-3.5" />
									<span>Theater</span>
								{/if}
							</Button>
						</div>
					</div>

					<!-- Description -->
					<div class="rounded-[6px] bg-[var(--surface)] px-4 py-3 text-sm">
						<p class="mb-1.5 text-xs font-semibold tabular-nums text-[var(--text)]">
							{formatCount(videoQuery.data.views)} views · {formatTimeAgo(
								videoQuery.data.createdAt || new Date().toISOString()
							)}
						</p>
						<p class="whitespace-pre-wrap leading-relaxed text-[var(--text)]">
							{videoQuery.data.description || 'No description provided.'}
						</p>

						{#if videoQuery.data.tags && videoQuery.data.tags.length > 0}
							<div class="mt-3 flex flex-wrap gap-2 text-xs">
								{#each videoQuery.data.tags as tag}
									<a
										href={`/search?q=${encodeURIComponent(tag.startsWith('#') ? tag : '#' + tag)}`}
										class="text-[var(--accent)] hover:underline"
									>
										#{tag.replace(/^#+/, '')}
									</a>
								{/each}
							</div>
						{/if}
					</div>

					{#if videoQuery.data.tmdb && !videoQuery.data.isAdult && !contentModeState.isAdult}
						<TmdbCard tmdb={videoQuery.data.tmdb} />
					{/if}
				</div>

				<WatchComments
					{videoId}
					resolvedVideoId={videoQuery.data.id}
					{uploaderUsername}
					uploaderId={videoQuery.data.uploaderId || videoQuery.data.uploader?.id}
					streamedComments={data.comments}
				/>

				<SaveToPlaylistModal
					videoId={videoQuery.data.id}
					bind:isOpen={() => isSaveModalOpen, (open) => { if (!open) closeSaveModal(); }}
				/>
			{/if}
		</div>
	</div>

	<!-- Up next (below comments) -->
	<WatchSidebar {videoId} {playlistId} streamedSuggestions={data.suggestions} />
</div>
