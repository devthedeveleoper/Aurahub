<script lang="ts">
	import { onMount } from 'svelte';
	import { goto } from '$app/navigation';
	import { fetchApi, getAuthToken, API_URL } from '#lib/postbox';
	import { resolveAvatar } from '#lib/avatar';
	import { getResident } from '#lib/resident.svelte';
	import { createQuery, createMutation, useQueryClient } from '@tanstack/svelte-query';

	const userState = getResident();
	import {
		Bell,
		Heart,
		MessageSquare,
		Reply,
		Video,
		CheckCheck,
		Trash2,
		X,
		Loader2,
		Sparkles
	} from 'lucide-svelte';
	import { Button } from '#lib/components/ui/button';

	const queryClient = useQueryClient();

	let isOpen = $state(false);
	let activeFilter = $state<'all' | 'unread'>('all');
	let dropdownRef: HTMLDivElement | null = $state(null);

	// Real-time toast state for new incoming notifications
	let toastNotification = $state<any>(null);
	let toastTimeout: any = null;

	function showRealtimeToast(notif: any) {
		toastNotification = notif;
		if (toastTimeout) clearTimeout(toastTimeout);
		toastTimeout = setTimeout(() => {
			toastNotification = null;
		}, 5000);
	}

	const notificationsQuery = createQuery(
		() => ({
			queryKey: ['notifications'],
			queryFn: async () => {
				if (!userState.user) return { notifications: [], unreadCount: 0 };
				const res = await fetchApi('/notifications?limit=30').catch(() => ({
					notifications: [],
					unreadCount: 0
				}));
				return res || { notifications: [], unreadCount: 0 };
			},
			enabled: !!userState.user,
			// Real-time updates handled by Valkey SSE stream; use 2 min gentle fallback
			refetchInterval: 120000
		}),
		() => queryClient
	);

	// Valkey-powered Real-time Server-Sent Events (SSE) Stream
	$effect(() => {
		if (!userState.user || typeof window === 'undefined') return;

		const token = getAuthToken();
		const streamUrl = token
			? `${API_URL}/notifications/stream?token=${encodeURIComponent(token)}`
			: `${API_URL}/notifications/stream`;
		const es = new EventSource(streamUrl, { withCredentials: true });

		es.addEventListener('init', (e: MessageEvent) => {
			try {
				const data = JSON.parse(e.data);
				if (typeof data.unreadCount === 'number') {
					queryClient.setQueryData(['notifications'], (old: any) => ({
						notifications: old?.notifications || [],
						unreadCount: data.unreadCount
					}));
				}
			} catch (err) {
				console.error('Failed to parse SSE init event:', err);
			}
		});

		es.addEventListener('notification', (e: MessageEvent) => {
			try {
				const data = JSON.parse(e.data);
				if (data.event === 'new_notification' && data.notification) {
					queryClient.setQueryData(['notifications'], (old: any) => {
						if (!old) {
							return { notifications: [data.notification], unreadCount: data.unreadCount ?? 1 };
						}
						const exists = old.notifications.some((n: any) => n.id === data.notification.id);
						if (exists) return old;
						return {
							notifications: [data.notification, ...old.notifications],
							unreadCount: data.unreadCount ?? ((old.unreadCount || 0) + 1)
						};
					});
					showRealtimeToast(data.notification);
				} else if (data.event === 'all_read') {
					queryClient.setQueryData(['notifications'], (old: any) => {
						if (!old) return old;
						return {
							...old,
							notifications: old.notifications.map((n: any) => ({ ...n, isRead: true })),
							unreadCount: 0
						};
					});
				} else if (data.event === 'notification_read') {
					queryClient.setQueryData(['notifications'], (old: any) => {
						if (!old) return old;
						return {
							...old,
							notifications: old.notifications.map((n: any) =>
								n.id === data.id ? { ...n, isRead: true } : n
							),
							unreadCount: data.unreadCount ?? Math.max(0, (old.unreadCount || 0) - 1)
						};
					});
				} else if (data.event === 'notification_deleted') {
					queryClient.setQueryData(['notifications'], (old: any) => {
						if (!old) return old;
						return {
							...old,
							notifications: old.notifications.filter((n: any) => n.id !== data.id),
							unreadCount: data.unreadCount ?? old.unreadCount
						};
					});
				} else if (data.event === 'all_cleared') {
					queryClient.setQueryData(['notifications'], {
						notifications: [],
						unreadCount: 0
					});
				} else if (data.event === 'unread_count_updated') {
					queryClient.setQueryData(['notifications'], (old: any) => ({
						notifications: old?.notifications || [],
						unreadCount: data.unreadCount
					}));
				} else if (data.event === 'batch_upload_progress') {
					window.dispatchEvent(new CustomEvent('batch_upload_progress', { detail: data }));
				}
			} catch (err) {
				console.error('Failed to parse real-time notification event:', err);
			}
		});

		es.onerror = () => {
			// EventSource will automatically attempt reconnection
		};

		return () => {
			es.close();
		};
	});

	const markAllReadMutation = createMutation(
		() => ({
			mutationFn: async () => {
				return await fetchApi('/notifications/read-all', { method: 'POST' });
			},
			onSuccess: () => {
				queryClient.invalidateQueries({ queryKey: ['notifications'] });
			}
		}),
		() => queryClient
	);

	const markSingleReadMutation = createMutation(
		() => ({
			mutationFn: async (id: string) => {
				return await fetchApi(`/notifications/${id}/read`, { method: 'POST' });
			},
			onSuccess: () => {
				queryClient.invalidateQueries({ queryKey: ['notifications'] });
			}
		}),
		() => queryClient
	);

	const deleteSingleMutation = createMutation(
		() => ({
			mutationFn: async (id: string) => {
				return await fetchApi(`/notifications/${id}`, { method: 'DELETE' });
			},
			onSuccess: () => {
				queryClient.invalidateQueries({ queryKey: ['notifications'] });
			}
		}),
		() => queryClient
	);

	const clearAllMutation = createMutation(
		() => ({
			mutationFn: async () => {
				return await fetchApi('/notifications', { method: 'DELETE' });
			},
			onSuccess: () => {
				queryClient.invalidateQueries({ queryKey: ['notifications'] });
			}
		}),
		() => queryClient
	);

	function toggleDropdown() {
		isOpen = !isOpen;
	}

	function closeDropdown() {
		isOpen = false;
	}

	function handleClickOutside(event: MouseEvent) {
		if (isOpen && dropdownRef && !dropdownRef.contains(event.target as Node)) {
			closeDropdown();
		}
	}

	onMount(() => {
		document.addEventListener('click', handleClickOutside);
		return () => {
			document.removeEventListener('click', handleClickOutside);
		};
	});

	function handleNotificationClick(n: any) {
		if (!n.isRead) {
			markSingleReadMutation.mutate(n.id);
		}
		closeDropdown();
		toastNotification = null;
		if (n.videoId) {
			goto(`/watch/${n.videoId}`);
		}
	}

	function handleDeleteNotification(e: Event, id: string) {
		e.stopPropagation();
		deleteSingleMutation.mutate(id);
	}

	function handleMarkAllRead() {
		markAllReadMutation.mutate();
	}

	function handleClearAll() {
		if (!confirm('Clear all notifications?')) return;
		clearAllMutation.mutate();
	}

	function formatTimeAgo(dateString: string): string {
		if (!dateString) return '';
		const now = new Date();
		const date = new Date(dateString);
		const seconds = Math.floor((now.getTime() - date.getTime()) / 1000);
		if (seconds < 60) return 'Just now';
		const minutes = Math.floor(seconds / 60);
		if (minutes < 60) return `${minutes}m ago`;
		const hours = Math.floor(minutes / 60);
		if (hours < 24) return `${hours}h ago`;
		const days = Math.floor(hours / 24);
		if (days < 30) return `${days}d ago`;
		return date.toLocaleDateString();
	}

	const notifications = $derived(notificationsQuery.data?.notifications || []);
	const unreadCount = $derived(notificationsQuery.data?.unreadCount || 0);
	const filteredNotifications = $derived(
		activeFilter === 'unread' ? notifications.filter((n: any) => !n.isRead) : notifications
	);
</script>

<!-- Real-time Toast Banner -->
{#if toastNotification}
	<div
		class="fixed top-16 right-3 left-3 z-[9999] flex items-start gap-2.5 rounded-[6px] border border-[var(--border)] bg-[var(--bg)] p-3 text-[var(--text)] sm:right-4 sm:left-auto sm:w-full sm:max-w-sm"
		role="status"
	>
		<img
			src={resolveAvatar(
				toastNotification.sender?.avatar,
				toastNotification.sender?.username || 'user'
			)}
			alt={toastNotification.sender?.username || 'User'}
			class="h-8 w-8 shrink-0 rounded-full border border-[var(--border)] object-cover"
		/>

		<button
			type="button"
			class="min-w-0 flex-1 cursor-pointer border-0 bg-transparent p-0 text-left"
			onclick={() => handleNotificationClick(toastNotification)}
		>
			<p class="truncate text-xs font-semibold text-[var(--text)]">
				{toastNotification.sender?.username || 'Someone'}
				<span class="ml-1 font-normal text-[var(--text-2)]">
					{#if toastNotification.type === 'like'}
						liked your video
					{:else if toastNotification.type === 'comment'}
						commented on your video
					{:else if toastNotification.type === 'reply'}
						replied to your comment
					{:else if toastNotification.type === 'new_video'}
						uploaded a new video
					{:else}
						sent a notification
					{/if}
				</span>
			</p>
			{#if toastNotification.comment?.text}
				<p class="mt-0.5 line-clamp-1 text-xs text-[var(--text-2)]">
					"{toastNotification.comment.text}"
				</p>
			{:else if toastNotification.video?.title}
				<p class="mt-0.5 line-clamp-1 text-xs text-[var(--text-2)]">
					{toastNotification.video.title}
				</p>
			{/if}
			<span class="mt-0.5 inline-block text-xs font-medium text-[var(--accent)]">View</span>
		</button>

		<button
			type="button"
			onclick={() => (toastNotification = null)}
			class="shrink-0 cursor-pointer rounded-[6px] p-1 text-[var(--text-2)] hover:bg-[var(--surface)] hover:text-[var(--text)]"
			aria-label="Dismiss notification"
		>
			<X class="h-3.5 w-3.5" />
		</button>
	</div>
{/if}

<div class="relative" bind:this={dropdownRef}>
	<!-- Bell Button -->
	<button
		type="button"
		onclick={toggleDropdown}
		class="relative flex h-9 w-9 cursor-pointer items-center justify-center rounded-[6px] text-[var(--text)] transition-colors duration-150 hover:bg-[var(--surface)]"
		aria-label="Notifications"
		title="Notifications"
	>
		<Bell class="h-4 w-4" />
		{#if unreadCount > 0}
			<span
				class="absolute top-1 right-1 flex h-4 min-w-[16px] items-center justify-center rounded-full bg-[var(--accent)] px-1 text-[10px] font-semibold tabular-nums text-[var(--accent-fg)]"
			>
				{unreadCount > 9 ? '9+' : unreadCount}
			</span>
		{/if}
	</button>

	<!-- Dropdown Popover -->
	{#if isOpen}
		<div
			class="fixed top-14 right-2 left-2 z-50 mt-1.5 overflow-hidden rounded-[6px] border border-[var(--border)] bg-[var(--bg)] text-[var(--text)] sm:absolute sm:top-full sm:right-0 sm:left-auto sm:w-96"
		>
			<!-- Header -->
			<div class="flex items-center justify-between border-b border-[var(--border)] bg-[var(--surface)] px-3 py-2.5">
				<div class="flex items-center gap-2">
					<h3 class="text-sm font-semibold text-[var(--text)]">Notifications</h3>
					{#if unreadCount > 0}
						<span class="text-xs font-medium tabular-nums text-[var(--text-2)]">
							{unreadCount} unread
						</span>
					{/if}
				</div>

				<div class="flex items-center gap-1">
					{#if unreadCount > 0}
						<button
							type="button"
							onclick={handleMarkAllRead}
							disabled={markAllReadMutation.isPending}
							class="cursor-pointer rounded-[6px] p-1.5 text-[var(--text-2)] transition-colors duration-150 hover:bg-[var(--hover)] hover:text-[var(--text)]"
							title="Mark all as read"
							aria-label="Mark all as read"
						>
							<CheckCheck class="h-4 w-4" />
						</button>
					{/if}
					{#if notifications.length > 0}
						<button
							type="button"
							onclick={handleClearAll}
							disabled={clearAllMutation.isPending}
							class="cursor-pointer rounded-[6px] p-1.5 text-[var(--text-2)] transition-colors duration-150 hover:bg-[var(--hover)] hover:text-[var(--danger)]"
							title="Clear all notifications"
							aria-label="Clear all notifications"
						>
							<Trash2 class="h-4 w-4" />
						</button>
					{/if}
				</div>
			</div>

			<!-- Filter Tabs -->
			<div class="flex border-b border-[var(--border)] px-3 text-xs font-medium">
				<button
					type="button"
					onclick={() => (activeFilter = 'all')}
					class="cursor-pointer border-b-2 px-2.5 py-2 tabular-nums transition-colors duration-150 {activeFilter === 'all'
						? 'border-[var(--accent)] font-semibold text-[var(--text)]'
						: 'border-transparent text-[var(--text-2)] hover:text-[var(--text)]'}"
				>
					All ({notifications.length})
				</button>
				<button
					type="button"
					onclick={() => (activeFilter = 'unread')}
					class="cursor-pointer border-b-2 px-2.5 py-2 tabular-nums transition-colors duration-150 {activeFilter === 'unread'
						? 'border-[var(--accent)] font-semibold text-[var(--text)]'
						: 'border-transparent text-[var(--text-2)] hover:text-[var(--text)]'}"
				>
					Unread ({unreadCount})
				</button>
			</div>

			<!-- Notifications List -->
			<div class="max-h-[380px] divide-y divide-[var(--border)] overflow-y-auto">
				{#if notificationsQuery.isPending}
					<div class="flex items-center justify-center gap-2 p-6 text-xs text-[var(--text-2)]">
						<Loader2 class="h-4 w-4 animate-spin" />
						<span>Loading notifications</span>
					</div>
				{:else if filteredNotifications.length === 0}
					<div class="px-4 py-8 text-center">
						<p class="text-sm font-medium text-[var(--text)]">
							{activeFilter === 'unread' ? 'No unread notifications' : 'No notifications'}
						</p>
						<p class="mt-1 text-xs text-[var(--text-2)]">
							Activity on your videos and comments appears here.
						</p>
					</div>
				{:else}
					{#each filteredNotifications as n (n.id)}
						<div
							role="button"
							tabindex="0"
							onkeydown={(e) => {
								if (e.key === 'Enter' || e.key === ' ') {
									e.preventDefault();
									handleNotificationClick(n);
								}
							}}
							onclick={() => handleNotificationClick(n)}
							class="group flex cursor-pointer items-start gap-2.5 p-3 transition-colors duration-150 hover:bg-[var(--surface)] {n.isRead ? '' : 'bg-[var(--surface)]/50'}"
						>
							<img
								src={resolveAvatar(n.sender?.avatar, n.sender?.username || 'user')}
								alt={n.sender?.username || 'User'}
								class="mt-0.5 h-8 w-8 shrink-0 rounded-full border border-[var(--border)] object-cover"
							/>

							<div class="min-w-0 flex-1">
								<p class="text-xs leading-snug text-[var(--text)]">
									<span class="font-semibold">{n.sender?.username || 'Someone'}</span>
									{#if n.type === 'like'}
										<span class="text-[var(--text-2)]"> liked your video</span>
									{:else if n.type === 'comment'}
										<span class="text-[var(--text-2)]"> commented on your video</span>
									{:else if n.type === 'reply'}
										<span class="text-[var(--text-2)]"> replied to your comment</span>
									{:else if n.type === 'new_video'}
										<span class="text-[var(--text-2)]"> uploaded a new video</span>
									{:else}
										<span class="text-[var(--text-2)]"> interacted with you</span>
									{/if}
								</p>

								{#if n.comment?.text}
									<p class="mt-1 line-clamp-2 text-xs text-[var(--text-2)]">"{n.comment.text}"</p>
								{:else if n.video?.title}
									<p class="mt-0.5 line-clamp-1 text-xs text-[var(--text-2)]">{n.video.title}</p>
								{/if}

								<div class="mt-1 flex items-center gap-1.5 text-xs tabular-nums text-[var(--text-2)]">
									<span>{formatTimeAgo(n.createdAt)}</span>
									{#if !n.isRead}
										<span class="h-1.5 w-1.5 rounded-full bg-[var(--accent)]"></span>
									{/if}
								</div>
							</div>

							<div class="flex shrink-0 items-center gap-1">
								{#if n.video?.thumbnailUrl}
									<img
										src={n.video.thumbnailUrl}
										alt={n.video.title || 'Video'}
										class="h-9 w-16 rounded-[6px] object-cover"
									/>
								{/if}
								<button
									type="button"
									onclick={(e) => handleDeleteNotification(e, n.id)}
									class="cursor-pointer rounded-[6px] p-1 text-[var(--text-2)] opacity-0 transition-opacity duration-150 group-hover:opacity-100 focus-visible:opacity-100 [@media(hover:none)]:opacity-100 hover:bg-[var(--hover)] hover:text-[var(--danger)]"
									title="Dismiss"
									aria-label="Dismiss notification"
								>
									<X class="h-3.5 w-3.5" />
								</button>
							</div>
						</div>
					{/each}
				{/if}
			</div>

			<!-- Footer -->
			<div class="border-t border-[var(--border)] bg-[var(--surface)] px-3 py-2 text-center">
				<a
					href="/notifications"
					onclick={closeDropdown}
					class="text-xs font-medium text-[var(--accent)] hover:underline"
				>
					View all notifications
				</a>
			</div>
		</div>
	{/if}
</div>
