<script lang="ts">
	import { goto } from '$app/navigation';
	import { fetchApi } from '#lib/postbox';
	import { resolveAvatar } from '#lib/avatar';
	import { getResident } from '#lib/resident.svelte';
	import { createQuery, createMutation, useQueryClient } from '@tanstack/svelte-query';

	const userState = getResident();
	import { CheckCheck, Trash2, X, Loader2 } from 'lucide-svelte';
	import { Button } from '#lib/components/ui/button';

	const queryClient = useQueryClient();

	let activeFilter = $state<'all' | 'unread'>('all');

	const notificationsQuery = createQuery(
		() => ({
			queryKey: ['notifications'],
			queryFn: async () => {
				if (!userState.user && userState.isLoaded) {
					goto('/login');
					return { notifications: [], unreadCount: 0 };
				}
				const res = await fetchApi('/notifications?limit=50').catch(() => ({
					notifications: [],
					unreadCount: 0
				}));
				return res || { notifications: [], unreadCount: 0 };
			},
			enabled: !!userState.user
		}),
		() => queryClient
	);

	const markAllReadMutation = createMutation(
		() => ({
			mutationFn: async () => await fetchApi('/notifications/read-all', { method: 'POST' }),
			onSuccess: () => queryClient.invalidateQueries({ queryKey: ['notifications'] })
		}),
		() => queryClient
	);

	const markSingleReadMutation = createMutation(
		() => ({
			mutationFn: async (id: string) => await fetchApi(`/notifications/${id}/read`, { method: 'POST' }),
			onSuccess: () => queryClient.invalidateQueries({ queryKey: ['notifications'] })
		}),
		() => queryClient
	);

	const deleteSingleMutation = createMutation(
		() => ({
			mutationFn: async (id: string) => await fetchApi(`/notifications/${id}`, { method: 'DELETE' }),
			onSuccess: () => queryClient.invalidateQueries({ queryKey: ['notifications'] })
		}),
		() => queryClient
	);

	const clearAllMutation = createMutation(
		() => ({
			mutationFn: async () => await fetchApi('/notifications', { method: 'DELETE' }),
			onSuccess: () => queryClient.invalidateQueries({ queryKey: ['notifications'] })
		}),
		() => queryClient
	);

	function handleNotificationClick(n: any) {
		if (!n.isRead) markSingleReadMutation.mutate(n.id);
		if (n.videoId) goto(`/watch/${n.videoId}`);
	}

	function handleDeleteNotification(e: Event, id: string) {
		e.stopPropagation();
		deleteSingleMutation.mutate(id);
	}

	function handleClearAll() {
		if (!confirm('Clear all notifications?')) return;
		clearAllMutation.mutate();
	}

	function formatTimeAgo(dateString: string): string {
		if (!dateString) return '';
		const seconds = Math.floor((Date.now() - new Date(dateString).getTime()) / 1000);
		if (seconds < 60) return 'just now';
		const minutes = Math.floor(seconds / 60);
		if (minutes < 60) return `${minutes}m ago`;
		const hours = Math.floor(minutes / 60);
		if (hours < 24) return `${hours}h ago`;
		const days = Math.floor(hours / 24);
		if (days < 30) return `${days}d ago`;
		return new Date(dateString).toLocaleDateString();
	}

	const notifications = $derived(notificationsQuery.data?.notifications || []);
	const unreadCount = $derived(notificationsQuery.data?.unreadCount || 0);
	const filteredNotifications = $derived(
		activeFilter === 'unread' ? notifications.filter((n: any) => !n.isRead) : notifications
	);
</script>

<svelte:head>
	<title>Notifications - Aurahub</title>
</svelte:head>

<div class="max-w-3xl space-y-4 pb-8">
	<div class="flex flex-wrap items-center justify-between gap-3 border-b border-[var(--border)] pb-3">
		<div>
			<h1 class="text-xl font-semibold text-[var(--text)]">Notifications</h1>
			<p class="mt-0.5 text-xs tabular-nums text-[var(--text-2)]">{unreadCount} unread</p>
		</div>
		<div class="flex items-center gap-2">
			{#if unreadCount > 0}
				<Button variant="outline" size="sm" onclick={() => markAllReadMutation.mutate()} disabled={markAllReadMutation.isPending}>
					<CheckCheck class="h-3.5 w-3.5" />
					Mark all read
				</Button>
			{/if}
			{#if notifications.length > 0}
				<Button variant="outline" size="sm" onclick={handleClearAll} disabled={clearAllMutation.isPending}>
					<Trash2 class="h-3.5 w-3.5" />
					Clear all
				</Button>
			{/if}
		</div>
	</div>

	<div class="flex gap-1 border-b border-[var(--border)] text-sm">
		<button
			type="button"
			onclick={() => (activeFilter = 'all')}
			class="cursor-pointer border-b-2 px-3 py-2 text-xs font-medium tabular-nums transition-colors duration-150 {activeFilter === 'all'
				? 'border-[var(--accent)] font-semibold text-[var(--text)]'
				: 'border-transparent text-[var(--text-2)] hover:text-[var(--text)]'}"
		>
			All ({notifications.length})
		</button>
		<button
			type="button"
			onclick={() => (activeFilter = 'unread')}
			class="cursor-pointer border-b-2 px-3 py-2 text-xs font-medium tabular-nums transition-colors duration-150 {activeFilter === 'unread'
				? 'border-[var(--accent)] font-semibold text-[var(--text)]'
				: 'border-transparent text-[var(--text-2)] hover:text-[var(--text)]'}"
		>
			Unread ({unreadCount})
		</button>
	</div>

	{#if notificationsQuery.isPending}
		<div class="flex items-center gap-2 py-8 text-sm text-[var(--text-2)]">
			<Loader2 class="h-4 w-4 animate-spin" />
			<span>Loading notifications</span>
		</div>
	{:else if filteredNotifications.length === 0}
		<div class="border-y border-[var(--border)] py-8">
			<h2 class="text-base font-semibold text-[var(--text)]">No notifications</h2>
			<p class="mt-1 text-sm text-[var(--text-2)]">
				{activeFilter === 'unread'
					? 'No unread notifications.'
					: 'Likes, comments, replies, and new uploads appear here.'}
			</p>
		</div>
	{:else}
		<div class="divide-y divide-[var(--border)] border-b border-[var(--border)]">
			{#each filteredNotifications as n (n.id)}
				<div
					role="button"
					tabindex="0"
					onclick={() => handleNotificationClick(n)}
					onkeydown={(e) => {
						if (e.key === 'Enter' || e.key === ' ') {
							e.preventDefault();
							handleNotificationClick(n);
						}
					}}
					class="group flex cursor-pointer items-start gap-3 py-3 transition-colors duration-150 hover:bg-[var(--surface)]/60 {n.isRead ? '' : 'bg-[var(--surface)]/40'}"
				>
					<img
						src={resolveAvatar(n.sender?.avatar, n.sender?.username || 'user')}
						alt={n.sender?.username || 'User'}
						class="mt-0.5 h-8 w-8 shrink-0 rounded-full border border-[var(--border)] object-cover"
					/>
					<div class="min-w-0 flex-1">
						<p class="text-sm leading-snug text-[var(--text)]">
							<span class="font-semibold">{n.sender?.username || 'Someone'}</span>
							{#if n.type === 'like'}
								<span class="text-[var(--text-2)]"> liked </span>
								{#if n.video?.title}<span class="font-medium">"{n.video.title}"</span>{/if}
							{:else if n.type === 'comment'}
								<span class="text-[var(--text-2)]"> commented on </span>
								{#if n.video?.title}<span class="font-medium">"{n.video.title}"</span>{/if}
							{:else if n.type === 'reply'}
								<span class="text-[var(--text-2)]"> replied on </span>
								{#if n.video?.title}<span class="font-medium">"{n.video.title}"</span>{/if}
							{:else if n.type === 'new_video'}
								<span class="text-[var(--text-2)]"> uploaded </span>
								{#if n.video?.title}<span class="font-medium">"{n.video.title}"</span>{/if}
							{/if}
						</p>
						{#if n.comment?.text}
							<p class="mt-1 line-clamp-2 text-xs text-[var(--text-2)]">"{n.comment.text}"</p>
						{/if}
						<div class="mt-1 flex items-center gap-2 text-xs tabular-nums text-[var(--text-2)]">
							<span>{formatTimeAgo(n.createdAt)}</span>
							{#if !n.isRead}
								<span class="inline-flex items-center gap-1 font-medium text-[var(--accent)]">
									<span class="h-1.5 w-1.5 rounded-full bg-[var(--accent)]"></span>
									Unread
								</span>
							{/if}
						</div>
					</div>
					<div class="flex shrink-0 items-center gap-1.5 sm:gap-2">
						{#if n.video?.thumbnailUrl}
							<img src={n.video.thumbnailUrl} alt={n.video.title || 'Video'} class="h-9 w-14 rounded-[6px] object-cover sm:h-10 sm:w-[72px]" />
						{/if}
						<button
							type="button"
							onclick={(e) => handleDeleteNotification(e, n.id)}
							class="cursor-pointer rounded-[6px] p-1 text-[var(--text-2)] opacity-0 transition-opacity duration-150 group-hover:opacity-100 focus-visible:opacity-100 [@media(hover:none)]:opacity-100 hover:bg-[var(--surface)] hover:text-[var(--danger)]"
							title="Dismiss"
							aria-label="Dismiss notification"
						>
							<X class="h-4 w-4" />
						</button>
					</div>
				</div>
			{/each}
		</div>
	{/if}
</div>
