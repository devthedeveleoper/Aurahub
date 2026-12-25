<script lang="ts">
	import { page } from '$app/state';
	import { goto } from '$app/navigation';
	import { fetchApi } from '#lib/postbox';
	import { resolveAvatar } from '#lib/avatar';
	import { infiniteScroll } from '#lib/actions';
	import { getResident } from '#lib/resident.svelte';
	import VideoThumbnail from '#lib/components/StampFrame.svelte';
	import { Loader2 } from 'lucide-svelte';
	import { createInfiniteQuery, createMutation, useQueryClient } from '@tanstack/svelte-query';
	import { Skeleton } from '#lib/components/ui/skeleton';
	import { Button } from '#lib/components/ui/button';
	import { getContentMode } from '#lib/gatekeeper.svelte';

	const userState = getResident();
	const contentModeState = getContentMode();

	let { data } = $props();

	const queryClient = useQueryClient();
	let username = $derived(page.params.username);

	let profileQuery = createInfiniteQuery(
		() => {
			const matchesSsr =
				!contentModeState.isAdult && data.profile?.user?.username === username;
			return {
				queryKey: ['profile', username, contentModeState.isAdult],
				queryFn: async ({ pageParam = 1 }) =>
					await fetchApi(`/users/profile/${username}?page=${pageParam}&limit=12`),
				getNextPageParam: (lastPage: any) =>
					lastPage?.hasMore ? (lastPage.currentPage || 1) + 1 : undefined,
				initialPageParam: 1,
				initialData: matchesSsr ? { pages: [data.profile], pageParams: [1] } : undefined
			};
		},
		() => queryClient
	);

	let firstPage = $derived(profileQuery.data?.pages?.[0]);
	let activeProfile = $derived(firstPage ?? data.profile);
	let profileVideos = $derived.by(() => {
		const seen = new Set<string>();
		const list: any[] = [];
		for (const p of profileQuery.data?.pages || []) {
			for (const v of p?.videos || []) {
				if (v.isShort) continue;
				const key = String(v.id || v.fileId);
				if (!key || seen.has(key)) continue;
				seen.add(key);
				list.push(v);
			}
		}
		return list;
	});

	let isOwnProfile = $derived(userState.user?.id === firstPage?.user?.id);

	const subscribeMutation = createMutation(() => ({
		mutationFn: async (userId: string) =>
			await fetchApi(`/users/${userId}/subscribe`, { method: 'POST' }),
		onMutate: async () => {
			const queryKey = ['profile', username, contentModeState.isAdult];
			await queryClient.cancelQueries({ queryKey });
			const previous = queryClient.getQueryData(queryKey);
			queryClient.setQueryData(queryKey, (old: any) => {
				if (!old?.pages?.[0]?.user) return old;
				const nextSubscribed = !old.pages[0].user.isSubscribed;
				const updatedFirst = {
					...old.pages[0],
					user: {
						...old.pages[0].user,
						isSubscribed: nextSubscribed,
						subscriberCount: Math.max(
							0,
							(old.pages[0].user.subscriberCount ?? 0) + (nextSubscribed ? 1 : -1)
						)
					}
				};
				return {
					...old,
					pages: [updatedFirst, ...old.pages.slice(1)]
				};
			});
			return { previous, queryKey };
		},
		onError: (_err, _vars, context: any) => {
			if (context?.queryKey && context.previous !== undefined) {
				queryClient.setQueryData(context.queryKey, context.previous);
			}
		},
		onSettled: () => profileQuery.refetch()
	}));

	function handleSubscribe() {
		if (!userState.user) {
			goto('/login');
			return;
		}
		if (firstPage?.user?.id) {
			subscribeMutation.mutate(firstPage.user.id);
		}
	}

	function formatDuration(seconds: number) {
		if (!seconds) return '';
		const m = Math.floor(seconds / 60);
		const s = Math.floor(seconds % 60);
		return `${m}:${s.toString().padStart(2, '0')}`;
	}

	function formatViews(count: number) {
		const n = count || 0;
		if (n >= 1_000_000) return `${(n / 1_000_000).toFixed(1)}M`;
		if (n >= 1_000) return `${(n / 1_000).toFixed(1)}K`;
		return `${n}`;
	}
</script>

<svelte:head>
	<title>{activeProfile?.user?.username ? `${activeProfile.user.username} - Aurahub` : username ? `${username} - Aurahub` : 'Channel - Aurahub'}</title>
	{#if activeProfile?.user}
		{@const desc = (activeProfile.user.bio || `Watch videos from ${activeProfile.user.username} on Aurahub`).slice(0, 160)}
		<meta name="description" content={desc} />
		<meta property="og:title" content={activeProfile.user.username} />
		<meta property="og:description" content={desc} />
		<meta property="og:type" content="profile" />
		{#if activeProfile.user.avatar}
			<meta property="og:image" content={activeProfile.user.avatar} />
		{/if}
	{/if}
</svelte:head>

{#if profileQuery.isPending}
	<div class="space-y-6 pb-8" aria-busy="true">
		<div class="flex items-center gap-4 border-b border-[var(--border)] pb-6">
			<Skeleton class="h-16 w-16 rounded-full" />
			<div class="space-y-2">
				<Skeleton class="h-6 w-40" />
				<Skeleton class="h-3.5 w-28" />
			</div>
		</div>
		<div class="grid grid-cols-1 gap-x-4 gap-y-6 sm:grid-cols-2 lg:grid-cols-3 xl:grid-cols-4">
			{#each Array(8) as _}
				<div class="flex flex-col gap-2">
					<Skeleton class="aspect-video w-full" />
					<Skeleton class="h-3.5 w-11/12" />
					<Skeleton class="h-3 w-1/2" />
				</div>
			{/each}
		</div>
	</div>
{:else if profileQuery.isError || !firstPage}
	<div class="max-w-lg border-y border-[var(--border)] py-8" role="alert">
		<h2 class="text-base font-semibold text-[var(--danger)]">Channel not found</h2>
		<p class="mt-1 text-sm text-[var(--text-2)]">{profileQuery.error?.message || 'User not found.'}</p>
		<Button variant="outline" size="sm" class="mt-3" onclick={() => profileQuery.refetch()}>Retry</Button>
	</div>
{:else}
	<div class="space-y-6 pb-8">
		{#if firstPage.user.banner}
			<div class="aspect-[3/1] w-full overflow-hidden rounded-[6px] bg-[var(--surface)] sm:aspect-[5/1]">
				<img
					src={firstPage.user.banner}
					alt={`${firstPage.user.username}'s banner`}
					class="h-full w-full object-cover"
				/>
			</div>
		{/if}

		<!-- Channel header -->
		<div class="flex flex-col gap-4 border-b border-[var(--border)] pb-5 sm:flex-row sm:items-center sm:justify-between">
			<div class="flex items-start gap-4 min-w-0">
				<img
					src={resolveAvatar(firstPage.user.avatar, firstPage.user.username)}
					alt={firstPage.user.username}
					class="h-16 w-16 shrink-0 rounded-full border border-[var(--border)] object-cover sm:h-20 sm:w-20"
				/>
				<div class="min-w-0">
					<h1 class="truncate text-2xl font-semibold tracking-tight text-[var(--text)]">
						{firstPage.user.username}
					</h1>
					<p class="mt-0.5 text-xs tabular-nums text-[var(--text-2)]">
						{firstPage.user.subscriberCount || 0} subscribers · {profileVideos.length} videos
					</p>
					{#if firstPage.user.bio}
						<p class="mt-2 max-w-2xl whitespace-pre-line text-sm text-[var(--text-2)]">
							{firstPage.user.bio}
						</p>
					{/if}
				</div>
			</div>

			<div class="shrink-0">
				{#if isOwnProfile}
					<Button variant="outline" size="sm" href="/profile">Edit settings</Button>
				{:else if userState.user}
					<Button
						variant={firstPage.user.isSubscribed ? 'secondary' : 'default'}
						size="sm"
						disabled={subscribeMutation.isPending}
						onclick={handleSubscribe}
					>
						{#if subscribeMutation.isPending}
							<Loader2 class="h-3.5 w-3.5 animate-spin" />
						{/if}
						{firstPage.user.isSubscribed ? 'Subscribed' : 'Subscribe'}
					</Button>
				{/if}
			</div>
		</div>

		<!-- Videos -->
		<div class="flex items-center justify-between">
			<h2 class="text-base font-semibold text-[var(--text)]">Videos</h2>
		</div>

		{#if profileVideos.length > 0}
			<div class="grid grid-cols-1 gap-x-4 gap-y-6 sm:grid-cols-2 lg:grid-cols-3 xl:grid-cols-4">
				{#each profileVideos as video (video.id || video.fileId)}
					<a href={`/watch/${video.fileId || video.id}`} class="group flex min-w-0 flex-col gap-2 rounded-[6px]">
						<VideoThumbnail {video} class="aspect-video w-full">
							{#if video.duration}
								<span class="absolute right-1.5 bottom-1.5 rounded-[6px] bg-[#121416]/85 px-1.5 py-0.5 text-xs font-medium leading-4 tabular-nums text-[#eceef0]">
									{formatDuration(video.duration)}
								</span>
							{/if}
						</VideoThumbnail>
						<div class="flex min-w-0 flex-col gap-0.5">
							<h3
								class="line-clamp-2 text-sm font-semibold leading-snug text-[var(--text)] transition-colors duration-150 group-hover:text-[var(--accent)]"
								title={video.title}
							>
								{video.title}
							</h3>
							<p class="text-xs tabular-nums text-[var(--text-2)]">
								{formatViews(video.views)} views · {new Date(video.created_at || video.createdAt || Date.now()).toLocaleDateString()}
							</p>
						</div>
					</a>
				{/each}
			</div>

			{#if profileQuery.hasNextPage}
				<div
					use:infiniteScroll={() => {
						if (profileQuery.hasNextPage && !profileQuery.isFetchingNextPage) {
							profileQuery.fetchNextPage();
						}
					}}
					class="mt-6 flex items-center justify-center py-4 text-xs text-[var(--text-2)]"
				>
					{#if profileQuery.isFetchingNextPage}
						<span class="inline-flex items-center gap-2">
							<Loader2 class="h-4 w-4 animate-spin" />
							Loading more videos
						</span>
					{/if}
				</div>
			{:else}
				<p class="mt-6 border-t border-[var(--border)] pt-4 text-center text-xs text-[var(--text-2)]">
					You're all caught up.
				</p>
			{/if}
		{:else}
			<div class="max-w-lg border-y border-[var(--border)] py-8">
				<p class="text-sm text-[var(--text-2)]">No videos uploaded yet.</p>
			</div>
		{/if}
	</div>
{/if}
