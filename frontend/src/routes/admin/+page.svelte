<script lang="ts">
	import { tick } from 'svelte';
	import type { Snapshot } from './$types';
	import { getResident } from '#lib/resident.svelte';
	import { fetchApi } from '#lib/postbox';
	import { resolveAvatar } from '#lib/avatar';
	import { infiniteScroll } from '#lib/actions';

	const userState = getResident();
	import { createQuery, createInfiniteQuery, useQueryClient } from '@tanstack/svelte-query';
	import {
		Shield,
		ShieldCheck,
		ShieldAlert,
		Users,
		Film,
		Eye,
		RefreshCw,
		Trash2,
		Search,
		Filter,
		Server,
		Database,
		Activity,
		CheckCircle2,
		XCircle,
		AlertTriangle,
		Crown,
		ExternalLink,
		Flame,
		Radio,
		Layers,
		Loader2,
		Play,
		Pause,
		Square,
		Check,
		ArrowRight,
		Zap,
		Power,
		Lock,
		Upload,
		MessageSquare,
		AlertOctagon
	} from 'lucide-svelte';
	import { Button } from '#lib/components/ui/button';
	import { Input } from '#lib/components/ui/input';
	import { Skeleton } from '#lib/components/ui/skeleton';
	import {
		Dialog,
		DialogContent,
		DialogHeader,
		DialogTitle,
		DialogDescription
	} from '#lib/components/ui/dialog';
	import TmdbPicker from '#lib/components/TmdbPicker.svelte';
	import { goto } from '$app/navigation';

	const queryClient = useQueryClient();

	let activeTab = $state<'overview' | 'videos' | 'users' | 'operations' | 'killswitches'>('overview');

	// Notification banner state
	let toastMessage = $state<{ type: 'success' | 'error'; text: string } | null>(null);
	function showToast(text: string, type: 'success' | 'error' = 'success') {
		toastMessage = { type, text };
		setTimeout(() => {
			if (toastMessage?.text === text) toastMessage = null;
		}, 4500);
	}

	// === Tab 1: Stats Query ===
	const statsQuery = createQuery(
		() => ({
			queryKey: ['admin', 'stats'],
			queryFn: async () => {
				return await fetchApi('/admin/stats');
			},
			enabled: !!userState.user?.isAdmin
		}),
		() => queryClient
	);

	function getSafePct(s: any): number {
		return s?.videos?.total > 0 ? Math.round((s.videos.safe / s.videos.total) * 100) : 100;
	}
	function getFreshCount(s: any): number {
		return Math.max(0, (s?.videos?.total || 0) - (s?.streamtape?.needingRefresh || 0));
	}
	function getFreshPct(s: any): number {
		const total = s?.videos?.total || 0;
		return total > 0 ? Math.round((getFreshCount(s) / total) * 100) : 100;
	}

	// === Tab 2: Videos State & Query ===
	let videoSearch = $state('');
	let videoAdultFilter = $state<'all' | 'true' | 'false'>('all');
	let videoStatusFilter = $state<string>('all');
	let videoVisibilityFilter = $state<string>('all');
	let videoSort = $state<'newest' | 'views' | 'needs_refresh'>('newest');

	let videoDebounceTimer: ReturnType<typeof setTimeout> | null = null;
	let activeVideoSearch = $state('');

	function handleVideoSearchInput(e: Event) {
		const val = (e.target as HTMLInputElement).value;
		videoSearch = val;
		if (videoDebounceTimer) clearTimeout(videoDebounceTimer);
		videoDebounceTimer = setTimeout(() => {
			activeVideoSearch = val.trim();
		}, 250);
	}

	const videosQuery = createInfiniteQuery(
		() => ({
			queryKey: [
				'admin',
				'videos',
				activeVideoSearch,
				videoAdultFilter,
				videoStatusFilter,
				videoVisibilityFilter,
				videoSort
			],
			queryFn: async ({ pageParam = 1 }) => {
				const params = new URLSearchParams({
					page: String(pageParam),
					limit: '20',
					q: activeVideoSearch,
					sort: videoSort
				});
				if (videoAdultFilter !== 'all') params.set('adult', videoAdultFilter);
				if (videoStatusFilter !== 'all') params.set('status', videoStatusFilter);
				if (videoVisibilityFilter !== 'all') params.set('visibility', videoVisibilityFilter);

				return await fetchApi(`/admin/videos?${params.toString()}`);
			},
			getNextPageParam: (lastPage: any) =>
				(lastPage?.page ?? 1) < (lastPage?.totalPages ?? 1) ? (lastPage.page ?? 1) + 1 : undefined,
			initialPageParam: 1,
			enabled: !!userState.user?.isAdmin && activeTab === 'videos'
		}),
		() => queryClient
	);

	let adminVideos = $derived.by(() => {
		const seen = new Set<string>();
		const list: any[] = [];
		for (const p of videosQuery.data?.pages || []) {
			for (const v of p?.videos || []) {
				const key = String(v.id || v.fileId);
				if (!key || seen.has(key)) continue;
				seen.add(key);
				list.push(v);
			}
		}
		return list;
	});
	let adminVideosTotal = $derived(videosQuery.data?.pages?.[0]?.total ?? adminVideos.length);
	let tmdbMatchVideo = $state<any>(null);

	// Video moderation action: Toggle isAdult
	let updatingVideoId = $state<string | null>(null);
	async function toggleVideoAdult(videoId: string, currentAdult: boolean) {
		updatingVideoId = videoId;
		try {
			await fetchApi(`/admin/videos/${videoId}`, {
				method: 'PUT',
				body: JSON.stringify({ isAdult: !currentAdult })
			});
			showToast(
				`Video updated to ${!currentAdult ? '18+ Adult' : 'Safe General'} classification.`
			);
			queryClient.invalidateQueries({ queryKey: ['admin', 'videos'] });
			queryClient.invalidateQueries({ queryKey: ['admin', 'stats'] });
		} catch (err: any) {
			showToast(err.message || 'Failed to update video classification', 'error');
		} finally {
			updatingVideoId = null;
		}
	}

	// Video moderation action: Change Visibility
	async function changeVideoVisibility(videoId: string, newVisibility: string) {
		updatingVideoId = videoId;
		try {
			await fetchApi(`/admin/videos/${videoId}`, {
				method: 'PUT',
				body: JSON.stringify({ visibility: newVisibility })
			});
			showToast(`Video visibility changed to ${newVisibility}.`);
			queryClient.invalidateQueries({ queryKey: ['admin', 'videos'] });
		} catch (err: any) {
			showToast(err.message || 'Failed to update visibility', 'error');
		} finally {
			updatingVideoId = null;
		}
	}

	// Video moderation action: Delete Video
	let deletingVideoId = $state<string | null>(null);
	async function deleteVideo(videoId: string, title: string) {
		if (!confirm(`Are you sure you want to permanently delete "${title}" platform-wide?`)) {
			return;
		}
		deletingVideoId = videoId;
		try {
			await fetchApi(`/admin/videos/${videoId}`, {
				method: 'DELETE'
			});
			showToast(`Video "${title}" deleted successfully.`);
			queryClient.invalidateQueries({ queryKey: ['admin', 'videos'] });
			queryClient.invalidateQueries({ queryKey: ['admin', 'stats'] });
		} catch (err: any) {
			showToast(err.message || 'Failed to delete video', 'error');
		} finally {
			deletingVideoId = null;
		}
	}

	// === Tab 3: Users State & Query ===
	let userSearch = $state('');
	let activeUserSearch = $state('');
	let userDebounceTimer: ReturnType<typeof setTimeout> | null = null;

	function handleUserSearchInput(e: Event) {
		const val = (e.target as HTMLInputElement).value;
		userSearch = val;
		if (userDebounceTimer) clearTimeout(userDebounceTimer);
		userDebounceTimer = setTimeout(() => {
			activeUserSearch = val.trim();
		}, 250);
	}

	const usersQuery = createInfiniteQuery(
		() => ({
			queryKey: ['admin', 'users', activeUserSearch],
			queryFn: async ({ pageParam = 1 }) => {
				const params = new URLSearchParams({
					page: String(pageParam),
					limit: '20',
					q: activeUserSearch
				});
				return await fetchApi(`/admin/users?${params.toString()}`);
			},
			getNextPageParam: (lastPage: any) =>
				(lastPage?.page ?? 1) < (lastPage?.totalPages ?? 1) ? (lastPage.page ?? 1) + 1 : undefined,
			initialPageParam: 1,
			enabled: !!userState.user?.isAdmin && activeTab === 'users'
		}),
		() => queryClient
	);

	let adminUsers = $derived.by(() => {
		const seen = new Set<string>();
		const list: any[] = [];
		for (const p of usersQuery.data?.pages || []) {
			for (const u of p?.users || []) {
				const key = String(u.id);
				if (!key || seen.has(key)) continue;
				seen.add(key);
				list.push(u);
			}
		}
		return list;
	});
	let adminUsersTotal = $derived(usersQuery.data?.pages?.[0]?.total ?? adminUsers.length);

	// User role action: Toggle Admin
	let updatingUserId = $state<string | null>(null);
	async function toggleUserAdmin(userId: string, currentAdmin: boolean, username: string) {
		if (
			!confirm(
				`Are you sure you want to ${currentAdmin ? 'REVOKE admin rights from' : 'GRANT admin privileges to'} ${username}?`
			)
		) {
			return;
		}
		updatingUserId = userId;
		try {
			await fetchApi(`/admin/users/${userId}/role`, {
				method: 'PUT',
				body: JSON.stringify({ isAdmin: !currentAdmin })
			});
			showToast(`Admin privileges ${!currentAdmin ? 'granted to' : 'revoked from'} ${username}.`);
			queryClient.invalidateQueries({ queryKey: ['admin', 'users'] });
		} catch (err: any) {
			showToast(err.message || 'Failed to update user role', 'error');
		} finally {
			updatingUserId = null;
		}
	}

	// User deletion action
	let deletingUserId = $state<string | null>(null);
	async function deleteUser(userId: string, username: string) {
		if (
			!confirm(
				`CRITICAL: Are you sure you want to delete user account "${username}"? All their uploads and playlists will be permanently deleted.`
			)
		) {
			return;
		}
		deletingUserId = userId;
		try {
			await fetchApi(`/admin/users/${userId}`, {
				method: 'DELETE'
			});
			showToast(`User account "${username}" deleted.`);
			queryClient.invalidateQueries({ queryKey: ['admin', 'users'] });
			queryClient.invalidateQueries({ queryKey: ['admin', 'stats'] });
		} catch (err: any) {
			showToast(err.message || 'Failed to delete user', 'error');
		} finally {
			deletingUserId = null;
		}
	}

	// === Tab 4: System Operations ===
	let isRunningRefreshCycle = $state(false);
	let refreshCycleLogs = $state<string[]>([]);
	let refreshDaysThreshold = $state(28);
	let refreshBatchLimit = $state(25);

	async function runRefreshCycle() {
		isRunningRefreshCycle = true;
		refreshCycleLogs = [
			`[${new Date().toLocaleTimeString()}] Triggering manual remote upload renewal cycle (Threshold: ${refreshDaysThreshold} days, Batch: ${refreshBatchLimit})...`
		];
		try {
			const res = await fetchApi(
				`/admin/actions/refresh-cycle?days=${refreshDaysThreshold}&limit=${refreshBatchLimit}`,
				{
					method: 'POST'
				}
			);
			refreshCycleLogs = [
				...refreshCycleLogs,
				`[${new Date().toLocaleTimeString()}] ${res.message || 'Success'}`,
				`[${new Date().toLocaleTimeString()}] Refreshed ${res.refreshed} video(s) upstream on Streamtape storage.`
			];
			showToast(`Renewal cycle finished: ${res.refreshed} video(s) renewed.`);
			queryClient.invalidateQueries({ queryKey: ['admin', 'stats'] });
		} catch (err: any) {
			refreshCycleLogs = [
				...refreshCycleLogs,
				`[${new Date().toLocaleTimeString()}] ERROR: ${err.message || 'Failed to execute refresh cycle'}`
			];
			showToast(err.message || 'Failed to execute renewal cycle', 'error');
		} finally {
			isRunningRefreshCycle = false;
		}
	}

	let isFlushingCache = $state(false);
	async function flushApiCache() {
		isFlushingCache = true;
		try {
			await fetchApi('/admin/actions/flush-cache', { method: 'POST' });
			showToast('Valkey/Redis cache flushed successfully across all API keys.');
		} catch (err: any) {
			showToast(err.message || 'Failed to flush cache', 'error');
		} finally {
			isFlushingCache = false;
		}
	}

	// === TMDB Enrichment & Backfill ===
	interface TmdbStatus {
		configured: boolean;
		credentialMode: string;
		videos: { total: number; matched: number; pending: number; notFound: number };
		playlists: { total: number; matched: number; pending: number; notFound: number };
	}

	const tmdbStatusQuery = createQuery<TmdbStatus>(
		() => ({
			queryKey: ['admin', 'tmdb-status'],
			queryFn: async () => await fetchApi('/admin/tmdb/status'),
			enabled: !!userState.user?.isAdmin && activeTab === 'operations'
		}),
		() => queryClient
	);

	let tmdbBackfillLimit = $state(25);
	let tmdbBackfillForce = $state(false);
	let isRunningTmdbBackfill = $state(false);
	let tmdbBackfillLogs = $state<string[]>([]);

	async function runTmdbBackfill() {
		isRunningTmdbBackfill = true;
		tmdbBackfillLogs = [
			`[${new Date().toLocaleTimeString()}] Starting TMDB backfill (limit=${tmdbBackfillLimit}, force=${tmdbBackfillForce})...`
		];
		try {
			const res = await fetchApi(
				`/admin/actions/tmdb-backfill?limit=${tmdbBackfillLimit}&force=${tmdbBackfillForce}`,
				{ method: 'POST' }
			);
			const s = res?.summary;
			if (s) {
				tmdbBackfillLogs = [
					...tmdbBackfillLogs,
					`[${new Date().toLocaleTimeString()}] Videos: ${s.videos.matched} matched, ${s.videos.notFound} not found, ${s.videos.failed} failed (${s.videos.processed} checked)`,
					`[${new Date().toLocaleTimeString()}] Playlists: ${s.playlists.matched} matched, ${s.playlists.notFound} not found, ${s.playlists.failed} failed (${s.playlists.processed} checked)`
				];
			}
			showToast(res?.message || 'TMDB backfill finished.');
			queryClient.invalidateQueries({ queryKey: ['admin', 'tmdb-status'] });
		} catch (err: any) {
			tmdbBackfillLogs = [
				...tmdbBackfillLogs,
				`[${new Date().toLocaleTimeString()}] ERROR: ${err.message || 'TMDB backfill failed'}`
			];
			showToast(err.message || 'TMDB backfill failed', 'error');
		} finally {
			isRunningTmdbBackfill = false;
		}
	}

	// === Forager Sync Controls ===
	interface ForagerStatus {
		enabled: boolean;
		running: boolean;
		paused: boolean;
		phase: string;
		sourceCollection: string;
		trackingCollection: string;
		intervalMinutes: number;
		lastStartedAt?: string | null;
		lastFinishedAt?: string | null;
		nextRunAt?: string | null;
		lastError?: string | null;
		progress?: { processed: number; total: number; remoteId?: string | null } | null;
		lastCycle?: {
			platformUnique: number;
			reconciledInserted: number;
			reconciledUpdated: number;
			reconciledDeleted: number;
			scannedLinks: number;
			pendingTitles: number;
			uploaded: number;
			skipped: number;
			failed: number;
		} | null;
	}

	const foragerQuery = createQuery<ForagerStatus>(
		() => ({
			queryKey: ['admin', 'forager'],
			queryFn: async () => await fetchApi('/admin/forager'),
			enabled: !!userState.user?.isAdmin && activeTab === 'operations',
			refetchInterval: 5000
		}),
		() => queryClient
	);

	let isForagerAction = $state(false);
	async function foragerAction(
		action: 'run' | 'stop' | 'pause',
		body?: Record<string, unknown>
	) {
		isForagerAction = true;
		try {
			const res = await fetchApi(`/admin/forager/${action}`, {
				method: 'POST',
				...(body ? { body: JSON.stringify(body) } : {})
			});
			showToast(res?.message || 'Forager updated.');
			await queryClient.invalidateQueries({ queryKey: ['admin', 'forager'] });
			await queryClient.refetchQueries({ queryKey: ['admin', 'forager'] });
		} catch (err: any) {
			showToast(err.message || `Failed to ${action} Forager`, 'error');
		} finally {
			isForagerAction = false;
		}
	}

	function foragerPhaseBadge(phase: string | undefined): string {
		switch (phase) {
			case 'uploading':
			case 'reconciling':
			case 'scanning':
				return 'bg-emerald-500/15 text-emerald-400';
			case 'rate_limited':
			case 'cooling_down':
			case 'stopping':
				return 'bg-amber-500/15 text-amber-400';
			case 'paused':
				return 'bg-orange-500/15 text-orange-400';
			case 'disabled':
				return 'bg-zinc-500/15 text-zinc-400';
			default:
				return 'bg-blue-500/15 text-blue-400';
		}
	}

	let wipeConfirmText = $state('');
	let wipeKeepAdmins = $state(true);
	let isWipingAll = $state(false);
	let wipeReport = $state<any>(null);

	async function wipeAllData() {
		if (wipeConfirmText.trim() !== 'WIPE_ALL_DATA') return;
		isWipingAll = true;
		wipeReport = null;
		try {
			const res = await fetchApi('/admin/actions/wipe-all', {
				method: 'POST',
				body: JSON.stringify({
					confirm: 'WIPE_ALL_DATA',
					keepAdmins: wipeKeepAdmins
				})
			});
			wipeReport = res;
			wipeConfirmText = '';
			showToast(res.message || 'All data wiped cleanly.');
			queryClient.invalidateQueries({ queryKey: ['admin'] });
			if (!wipeKeepAdmins) {
				userState.user = null;
				setTimeout(() => goto('/'), 1200);
			}
		} catch (err: any) {
			showToast(err.message || 'Failed to wipe platform data', 'error');
		} finally {
			isWipingAll = false;
		}
	}

	function formatNumber(num: number | undefined): string {
		if (num === undefined || num === null) return '0';
		return new Intl.NumberFormat().format(num);
	}

	function formatDate(dateStr: string | undefined): string {
		if (!dateStr) return 'N/A';
		const d = new Date(dateStr);
		return d.toLocaleDateString(undefined, {
			year: 'numeric',
			month: 'short',
			day: 'numeric'
		});
	}

	function formatDateTime(dateStr: string | undefined): string {
		if (!dateStr) return 'Default (System Start)';
		const d = new Date(dateStr);
		return d.toLocaleString(undefined, {
			month: 'short',
			day: 'numeric',
			hour: '2-digit',
			minute: '2-digit',
			second: '2-digit'
		});
	}

	// === Tab 5: Kill Switches & Superpowers ===
	interface KillSwitch {
		key: string;
		name?: string;
		description?: string;
		is_active?: boolean;
		enabled?: boolean;
		updated_by?: string;
		updatedBy?: string;
		updated_at?: string;
		updatedAt?: string;
	}

	const killSwitchesQuery = createQuery<Record<string, KillSwitch>>(
		() => ({
			queryKey: ['admin', 'kill-switches'],
			queryFn: async () => {
				const res = await fetchApi('/admin/kill-switches');
				return res?.switches || res || {};
			},
			enabled: !!userState.user?.isAdmin,
			refetchInterval: 5000
		}),
		() => queryClient
	);

	let togglingKey = $state<string | null>(null);

	async function toggleKillSwitch(key: string, currentState: boolean) {
		togglingKey = key;
		const newState = !currentState;
		try {
			await fetchApi('/admin/kill-switches', {
				method: 'POST',
				body: JSON.stringify({
					key,
					enabled: newState,
					is_active: newState
				})
			});
			showToast(`Superpower kill switch "${key}" is now ${newState ? 'ARMED' : 'DISARMED'}.`);
			await queryClient.invalidateQueries({ queryKey: ['admin', 'kill-switches'] });
			await queryClient.refetchQueries({ queryKey: ['admin', 'kill-switches'] });
		} catch (err: any) {
			showToast(err.message || 'Failed to update kill switch', 'error');
		} finally {
			togglingKey = null;
		}
	}

	let isBulkOperating = $state(false);
	async function bulkSetKillSwitches(activateAll: boolean) {
		const actionPrompt = activateAll
			? 'ARE YOU SURE? This will immediately trigger TOTAL PLATFORM LOCKDOWN, freezing all uploads, streaming, registrations, and comments.'
			: 'Are you sure you want to DISARM all kill switches and restore standard platform operations?';
		if (!confirm(actionPrompt)) {
			return;
		}
		isBulkOperating = true;
		const keys = ['maintenance_mode', 'freeze_uploads', 'freeze_streaming', 'freeze_registration', 'freeze_comments'];
		try {
			for (const key of keys) {
				await fetchApi('/admin/kill-switches', {
					method: 'POST',
					body: JSON.stringify({ key, enabled: activateAll, is_active: activateAll })
				});
			}
			showToast(`All kill switches have been ${activateAll ? 'ARMED' : 'DISARMED'} successfully.`);
			await queryClient.invalidateQueries({ queryKey: ['admin', 'kill-switches'] });
			await queryClient.refetchQueries({ queryKey: ['admin', 'kill-switches'] });
		} catch (err: any) {
			showToast(err.message || 'Failed bulk kill switch update', 'error');
		} finally {
			isBulkOperating = false;
		}
	}

	function isSwitchActive(sw: KillSwitch | undefined): boolean {
		if (!sw) return false;
		return Boolean(sw.is_active || sw.enabled);
	}

	function countActiveKillSwitches(switches: Record<string, KillSwitch> | undefined): number {
		if (!switches) return 0;
		return Object.values(switches).filter((s) => isSwitchActive(s)).length;
	}

	let maintenance = $derived(killSwitchesQuery.data?.['maintenance_mode']);
	let uploads = $derived(killSwitchesQuery.data?.['freeze_uploads']);
	let streaming = $derived(killSwitchesQuery.data?.['freeze_streaming']);
	let reg = $derived(killSwitchesQuery.data?.['freeze_registration']);
	let comments = $derived(killSwitchesQuery.data?.['freeze_comments']);

	let isMaintenanceActive = $derived(isSwitchActive(maintenance));
	let isUploadsActive = $derived(isSwitchActive(uploads));
	let isStreamingActive = $derived(isSwitchActive(streaming));
	let isRegistrationActive = $derived(isSwitchActive(reg));
	let isCommentsActive = $derived(isSwitchActive(comments));

	export const snapshot: Snapshot<{
		activeTab: typeof activeTab;
		videoSearch: string;
		activeVideoSearch: string;
		videoAdultFilter: typeof videoAdultFilter;
		videoStatusFilter: string;
		videoVisibilityFilter: string;
		videoSort: typeof videoSort;
		userSearch: string;
		activeUserSearch: string;
		scrollY: number;
	}> = {
		capture: () => ({
			activeTab,
			videoSearch,
			activeVideoSearch,
			videoAdultFilter,
			videoStatusFilter,
			videoVisibilityFilter,
			videoSort,
			userSearch,
			activeUserSearch,
			scrollY: typeof window !== 'undefined' ? window.scrollY : 0
		}),
		restore: (value) => {
			if (!value) return;
			activeTab = value.activeTab;
			videoSearch = value.videoSearch;
			activeVideoSearch = value.activeVideoSearch;
			videoAdultFilter = value.videoAdultFilter;
			videoStatusFilter = value.videoStatusFilter;
			videoVisibilityFilter = value.videoVisibilityFilter;
			videoSort = value.videoSort;
			userSearch = value.userSearch;
			activeUserSearch = value.activeUserSearch;
			if (value.scrollY > 0) {
				tick().then(() => {
					requestAnimationFrame(() => {
						window.scrollTo({ top: value.scrollY, behavior: 'instant' });
					});
				});
			}
		}
	};
</script>

<svelte:head>
	<title>Admin Dashboard - Aurahub</title>
</svelte:head>

{#if !userState.isLoaded}
	<div class="flex h-96 items-center justify-center">
		<Loader2 class="h-8 w-8 animate-spin text-primary" />
	</div>
{:else if !userState.user?.isAdmin}
	<!-- Access Denied -->
	<div class="mx-auto max-w-xl py-16 text-center">
		<div class="rounded-[6px] border border-destructive/30 bg-destructive/10 p-8">
			<div class="mx-auto mb-4 flex h-16 w-16 items-center justify-center rounded-[6px] bg-destructive/20 text-destructive">
				<ShieldAlert class="h-8 w-8" />
			</div>
			<h1 class="text-2xl font-semibold text-foreground">Access Restricted</h1>
			<p class="mt-2 text-sm text-muted-foreground leading-relaxed">
				You must have administrator privileges to access the Aurahub Admin Console. If you believe this is an error, contact the system administrator.
			</p>
			<div class="mt-6 flex justify-center gap-3">
				<Button onclick={() => goto('/')} variant="outline" class="rounded-[6px]">
					Return to Feed
				</Button>
				<Button onclick={() => goto('/profile')} class="rounded-[6px]">
					My Profile
				</Button>
			</div>
		</div>
	</div>
{:else}
	<!-- Admin Panel Main Content -->
	<div class="space-y-6">
		<!-- Header Banner -->
		<div class="relative overflow-hidden rounded-[6px] border border-amber-500/20 bg-[var(--surface)] p-4 sm:p-6 md:p-8">
			<div class="relative z-10 flex flex-col gap-4 sm:flex-row sm:items-center sm:justify-between">
				<div class="space-y-1.5">
					<div class="inline-flex items-center gap-2 rounded-[6px] border border-amber-500/30 bg-amber-500/15 px-3 py-1 text-xs font-semibold text-amber-500">
						<Crown class="h-3.5 w-3.5" />
						<span>Aurahub Operations Control</span>
					</div>
					<h1 class="text-2xl font-semibold tracking-tight text-foreground md:text-3xl">
						Admin Dashboard & Moderation
					</h1>
					<p class="text-xs text-muted-foreground md:text-sm">
						Platform-wide content moderation, video renewal lifecycle, user management, and infrastructure diagnostics.
					</p>
				</div>

				<!-- Live Status Pills & Quick Actions -->
				<div class="flex flex-wrap items-center gap-2.5">
					<div class="flex items-center gap-1.5 rounded-[6px] border border-emerald-500/30 bg-emerald-500/10 px-3 py-1.5 text-xs font-semibold text-emerald-400">
						<span class="h-2 w-2 rounded-full bg-emerald-400"></span>
						<span>System Healthy</span>
					</div>
					<Button
						variant="outline"
						size="sm"
						onclick={() => queryClient.invalidateQueries()}
						class="rounded-[6px] gap-1.5 text-xs font-medium"
					>
						<RefreshCw class="h-3.5 w-3.5" />
						<span>Sync Data</span>
					</Button>
				</div>
			</div>
		</div>

		<!-- Toast Notification -->
		{#if toastMessage}
			<div
				class="animate-in fade-in slide-in-from-top-2 flex items-center justify-between rounded-[6px] border px-4 py-3 text-sm font-semibold duration-150 {toastMessage.type === 'success' ? 'border-emerald-500/40 bg-emerald-500/15 text-emerald-400' : 'border-destructive/40 bg-destructive/15 text-destructive'}"
			>
				<div class="flex items-center gap-2.5">
					{#if toastMessage.type === 'success'}
						<CheckCircle2 class="h-4 w-4 shrink-0 text-emerald-400" />
					{:else}
						<AlertTriangle class="h-4 w-4 shrink-0 text-destructive" />
					{/if}
					<span>{toastMessage.text}</span>
				</div>
				<button
					type="button"
					onclick={() => (toastMessage = null)}
					class="text-xs opacity-70 hover:opacity-100"
				>
					✕
				</button>
			</div>
		{/if}

		<!-- Navigation Tabs -->
		<div class="flex items-center gap-2 overflow-x-auto border-b pb-1">
			<button
				type="button"
				onclick={() => (activeTab = 'overview')}
				class="flex shrink-0 items-center gap-2 rounded-[6px] px-3.5 py-2 text-xs font-semibold whitespace-nowrap transition-all sm:px-4 sm:py-2.5 sm:text-sm {activeTab === 'overview' ? 'bg-primary text-primary-foreground' : 'text-muted-foreground hover:bg-muted hover:text-foreground'}"
			>
				<Activity class="h-4 w-4 shrink-0" />
				<span>Overview & KPIs</span>
			</button>
			<button
				type="button"
				onclick={() => (activeTab = 'videos')}
				class="flex shrink-0 items-center gap-2 rounded-[6px] px-3.5 py-2 text-xs font-semibold whitespace-nowrap transition-all sm:px-4 sm:py-2.5 sm:text-sm {activeTab === 'videos' ? 'bg-primary text-primary-foreground' : 'text-muted-foreground hover:bg-muted hover:text-foreground'}"
			>
				<Film class="h-4 w-4 shrink-0" />
				<span>Video Moderation</span>
				{#if statsQuery.data?.videos?.total}
					<span class="rounded-[6px] bg-background/20 px-2 py-0.5 text-xs font-semibold">
						{statsQuery.data.videos.total}
					</span>
				{/if}
			</button>
			<button
				type="button"
				onclick={() => (activeTab = 'users')}
				class="flex shrink-0 items-center gap-2 rounded-[6px] px-3.5 py-2 text-xs font-semibold whitespace-nowrap transition-all sm:px-4 sm:py-2.5 sm:text-sm {activeTab === 'users' ? 'bg-primary text-primary-foreground' : 'text-muted-foreground hover:bg-muted hover:text-foreground'}"
			>
				<Users class="h-4 w-4 shrink-0" />
				<span>User Directory</span>
				{#if statsQuery.data?.users?.total}
					<span class="rounded-[6px] bg-background/20 px-2 py-0.5 text-xs font-semibold">
						{statsQuery.data.users.total}
					</span>
				{/if}
			</button>
			<button
				type="button"
				onclick={() => (activeTab = 'operations')}
				class="flex shrink-0 items-center gap-2 rounded-[6px] px-3.5 py-2 text-xs font-semibold whitespace-nowrap transition-all sm:px-4 sm:py-2.5 sm:text-sm {activeTab === 'operations' ? 'bg-primary text-primary-foreground' : 'text-muted-foreground hover:bg-muted hover:text-foreground'}"
			>
				<Server class="h-4 w-4 shrink-0" />
				<span>Operations & Lifecycle</span>
				{#if statsQuery.data?.streamtape?.needingRefresh > 0}
					<span class="rounded-[6px] bg-amber-500/20 px-2 py-0.5 text-xs font-semibold text-amber-400">
						{statsQuery.data.streamtape.needingRefresh} due
					</span>
				{/if}
			</button>
			<button
				type="button"
				onclick={() => (activeTab = 'killswitches')}
				class="flex shrink-0 items-center gap-2 rounded-[6px] px-3.5 py-2 text-xs font-semibold whitespace-nowrap transition-all sm:px-4 sm:py-2.5 sm:text-sm {activeTab === 'killswitches' ? 'bg-primary text-primary-foreground' : 'text-muted-foreground hover:bg-muted hover:text-foreground'}"
			>
				<Zap class="h-4 w-4 shrink-0 {countActiveKillSwitches(killSwitchesQuery.data) > 0 ? 'text-amber-400 fill-amber-400' : ''}" />
				<span>Kill Switches & Superpowers</span>
				{#if countActiveKillSwitches(killSwitchesQuery.data) > 0}
					<span class="rounded-[6px] bg-destructive/30 border border-destructive/50 px-2 py-0.5 text-xs font-semibold text-destructive">
						{countActiveKillSwitches(killSwitchesQuery.data)} ARMED
					</span>
				{:else}
					<span class="rounded-[6px] bg-emerald-500/20 px-2 py-0.5 text-xs font-semibold text-emerald-400">
						NORMAL
					</span>
				{/if}
			</button>
		</div>

		<!-- ================= TAB 1: OVERVIEW & KPIS ================= -->
		{#if activeTab === 'overview'}
			<div class="space-y-6">
				<!-- KPI Metric Cards Grid -->
				{#if statsQuery.isPending}
					<div class="grid grid-cols-1 gap-4 sm:grid-cols-2 lg:grid-cols-4">
						{#each Array(4) as _}
							<Skeleton class="h-32 rounded-[6px]" />
						{/each}
					</div>
				{:else if statsQuery.data}
					{@const s = statsQuery.data}
					<div class="grid grid-cols-1 gap-4 sm:grid-cols-2 lg:grid-cols-4">
						<!-- Card 1: Users -->
						<div class="group relative overflow-hidden rounded-[6px] border border-border/80 bg-card p-4 transition-all hover:border-[var(--accent)] sm:p-6">
							<div class="flex items-center justify-between">
								<span class="text-xs font-semibold text-muted-foreground">Registered Users</span>
								<div class="rounded-[6px] bg-blue-500/10 p-2.5 text-blue-500">
									<Users class="h-5 w-5" />
								</div>
							</div>
							<p class="mt-3 text-3xl font-semibold tracking-tight text-foreground">{formatNumber(s.users.total)}</p>
							<div class="mt-2 flex items-center justify-between text-xs text-muted-foreground">
								<span>18+ Enabled: <strong class="text-foreground">{s.users.adultEnabled}</strong></span>
								<span class="text-emerald-500">+{s.users.recentSignups} this wk</span>
							</div>
						</div>

						<!-- Card 2: Videos -->
						<div class="group relative overflow-hidden rounded-[6px] border border-border/80 bg-card p-4 transition-all hover:border-[var(--accent)] sm:p-6">
							<div class="flex items-center justify-between">
								<span class="text-xs font-semibold text-muted-foreground">Total Videos</span>
								<div class="rounded-[6px] bg-purple-500/10 p-2.5 text-purple-500">
									<Film class="h-5 w-5" />
								</div>
							</div>
							<p class="mt-3 text-3xl font-semibold tracking-tight text-foreground">{formatNumber(s.videos.total)}</p>
							<div class="mt-2 flex items-center gap-2 text-xs">
								<span class="rounded-[6px] bg-emerald-500/15 px-2 py-0.5 font-semibold text-emerald-500">{s.videos.safe} Safe</span>
								<span class="rounded-[6px] bg-rose-500/15 px-2 py-0.5 font-semibold text-rose-500">{s.videos.adult} 18+</span>
							</div>
						</div>

						<!-- Card 3: Views & Plays -->
						<div class="group relative overflow-hidden rounded-[6px] border border-border/80 bg-card p-4 transition-all hover:border-[var(--accent)] sm:p-6">
							<div class="flex items-center justify-between">
								<span class="text-xs font-semibold text-muted-foreground">Platform Views</span>
								<div class="rounded-[6px] bg-amber-500/10 p-2.5 text-amber-500">
									<Eye class="h-5 w-5" />
								</div>
							</div>
							<p class="mt-3 text-3xl font-semibold tracking-tight text-foreground">{formatNumber(s.videos.totalViews)}</p>
							<div class="mt-2 flex items-center gap-3 text-xs text-muted-foreground">
								<span>{formatNumber(s.engagement.likes)} Likes</span>
								<span>•</span>
								<span>{formatNumber(s.engagement.comments)} Comments</span>
							</div>
						</div>

						<!-- Card 4: Streamtape Health -->
						<div class="group relative overflow-hidden rounded-[6px] border border-border/80 bg-card p-4 transition-all hover:border-[var(--accent)] sm:p-6">
							<div class="flex items-center justify-between">
								<span class="text-xs font-semibold text-muted-foreground">Streamtape Storage</span>
								<div class="rounded-[6px] bg-rose-500/10 p-2.5 text-rose-500">
									<Database class="h-5 w-5" />
								</div>
							</div>
							<p class="mt-3 text-3xl font-semibold tracking-tight text-foreground">
								{formatNumber(s.streamtape.active)} <span class="text-sm font-normal text-muted-foreground">Active</span>
							</p>
							<div class="mt-2 flex items-center justify-between text-xs">
								<span class="text-muted-foreground">Dead: <strong class="text-destructive">{s.streamtape.dead}</strong></span>
								<span class="font-semibold text-amber-400">{s.streamtape.needingRefresh} due refresh</span>
							</div>
						</div>
					</div>

					<!-- Visual Distribution Bars -->
					<div class="grid grid-cols-1 gap-6 lg:grid-cols-2">
						<!-- Content Distribution Card -->
						<div class="rounded-[6px] border border-border/80 bg-card p-4 sm:p-6">
							<div class="mb-4 flex flex-wrap items-center justify-between gap-2">
								<h2 class="text-base font-semibold text-foreground">Content Classification Ratio</h2>
								<span class="text-xs text-muted-foreground">Safe vs 18+ Content</span>
							</div>
							<div class="space-y-3">
								<div class="flex h-4 w-full overflow-hidden rounded-[6px] bg-muted">
									<div class="bg-emerald-500 transition-all duration-150" style="width: {getSafePct(s)}%"></div>
									<div class="bg-rose-500 transition-all duration-150" style="width: {100 - getSafePct(s)}%"></div>
								</div>
								<div class="flex flex-wrap items-center justify-between gap-2 text-xs font-semibold">
									<span class="flex items-center gap-1.5 text-emerald-500">
										<span class="h-2.5 w-2.5 rounded-full bg-emerald-500"></span>
										General Safe: {s.videos.safe} ({getSafePct(s)}%)
									</span>
									<span class="flex items-center gap-1.5 text-rose-500">
										<span class="h-2.5 w-2.5 rounded-full bg-rose-500"></span>
										18+ Mature: {s.videos.adult} ({100 - getSafePct(s)}%)
									</span>
								</div>
							</div>
						</div>

						<!-- Storage Renewal Health Card -->
						<div class="rounded-[6px] border border-border/80 bg-card p-4 sm:p-6">
							<div class="mb-4 flex flex-wrap items-center justify-between gap-2">
								<h2 class="text-base font-semibold text-foreground">Streamtape 28-Day Renewal Status</h2>
								<span class="text-xs text-muted-foreground">Anti-Expiration Health</span>
							</div>
							<div class="space-y-3">
								<div class="flex h-4 w-full overflow-hidden rounded-[6px] bg-muted">
									<div class="bg-blue-500 transition-all duration-150" style="width: {getFreshPct(s)}%"></div>
									<div class="bg-amber-500 transition-all duration-150" style="width: {100 - getFreshPct(s)}%"></div>
								</div>
								<div class="flex flex-wrap items-center justify-between gap-2 text-xs font-semibold">
									<span class="text-blue-400">Fresh / Active: {getFreshCount(s)} ({getFreshPct(s)}%)</span>
									<span class="text-amber-400">Due Renewal (&gt;28d): {s.streamtape.needingRefresh} ({100 - getFreshPct(s)}%)</span>
								</div>
							</div>
						</div>
					</div>

					<!-- Quick Actions Row -->
					<div class="grid grid-cols-1 gap-4 sm:grid-cols-3">
						<button
							type="button"
							onclick={() => (activeTab = 'videos')}
							class="flex items-center justify-between rounded-[6px] border border-border/80 bg-card p-4 text-left transition-all hover:border-primary hover:bg-muted/40"
						>
							<div class="flex items-center gap-3">
								<div class="rounded-[6px] bg-purple-500/15 p-2.5 text-purple-400">
									<Film class="h-5 w-5" />
								</div>
								<div>
									<p class="text-sm font-semibold text-foreground">Moderate Videos</p>
									<p class="text-xs text-muted-foreground">Recategorize or delete videos</p>
								</div>
							</div>
							<ArrowRight class="h-4 w-4 opacity-50" />
						</button>

						<button
							type="button"
							onclick={() => (activeTab = 'users')}
							class="flex items-center justify-between rounded-[6px] border border-border/80 bg-card p-4 text-left transition-all hover:border-primary hover:bg-muted/40"
						>
							<div class="flex items-center gap-3">
								<div class="rounded-[6px] bg-blue-500/15 p-2.5 text-blue-400">
									<Users class="h-5 w-5" />
								</div>
								<div>
									<p class="text-sm font-semibold text-foreground">Manage Users</p>
									<p class="text-xs text-muted-foreground">Permissions and roles</p>
								</div>
							</div>
							<ArrowRight class="h-4 w-4 opacity-50" />
						</button>

						<button
							type="button"
							onclick={() => (activeTab = 'operations')}
							class="flex items-center justify-between rounded-[6px] border border-border/80 bg-card p-4 text-left transition-all hover:border-primary hover:bg-muted/40"
						>
							<div class="flex items-center gap-3">
								<div class="rounded-[6px] bg-amber-500/15 p-2.5 text-amber-400">
									<Server class="h-5 w-5" />
								</div>
								<div>
									<p class="text-sm font-semibold text-foreground">28-Day Re-upload Tool</p>
									<p class="text-xs text-muted-foreground">Run remote renewal cycle</p>
								</div>
							</div>
							<ArrowRight class="h-4 w-4 opacity-50" />
						</button>
					</div>
				{/if}
			</div>
		{/if}

		<!-- ================= TAB 2: VIDEO MODERATION ================= -->
		{#if activeTab === 'videos'}
			<div class="space-y-4">
				<!-- Search & Filter Controls -->
				<div class="flex flex-col gap-3 rounded-[6px] border border-border/80 bg-card p-4 sm:flex-row sm:items-center sm:justify-between">
					<div class="relative flex-1">
						<Search class="pointer-events-none absolute top-1/2 left-3 h-4 w-4 -translate-y-1/2 text-muted-foreground" />
						<input
							type="text"
							value={videoSearch}
							oninput={handleVideoSearchInput}
							placeholder="Search videos by title or uploader username..."
							class="w-full rounded-[6px] border border-border bg-background py-2 pr-4 pl-9 text-sm focus:ring-2 focus:ring-primary/20 focus:outline-none"
						/>
					</div>

					<div class="flex flex-wrap items-center gap-2">
						<!-- Adult Filter -->
						<select
							bind:value={videoAdultFilter}
							class="rounded-[6px] border border-border bg-background px-3 py-2 text-xs font-semibold focus:outline-none"
						>
							<option value="all">All Content</option>
							<option value="false">🛡️ Safe Only</option>
							<option value="true">🔞 18+ Adult Only</option>
						</select>

						<!-- Streamtape Status Filter -->
						<select
							bind:value={videoStatusFilter}
							class="rounded-[6px] border border-border bg-background px-3 py-2 text-xs font-semibold focus:outline-none"
						>
							<option value="all">All Stream Status</option>
							<option value="active">🟢 Active</option>
							<option value="pending">🟡 Pending</option>
							<option value="dead">🔴 Dead</option>
						</select>

						<!-- Sort Filter -->
						<select
							bind:value={videoSort}
							class="rounded-[6px] border border-border bg-background px-3 py-2 text-xs font-semibold focus:outline-none"
						>
							<option value="newest">Newest First</option>
							<option value="views">Most Views</option>
							<option value="needs_refresh">Needs 28d Renewal</option>
						</select>
					</div>
				</div>

				<!-- Video Table -->
				<div class="overflow-hidden rounded-[6px] border border-border/80 bg-card">
					{#if videosQuery.isPending}
						<div class="p-8 space-y-3">
							{#each Array(5) as _}
								<Skeleton class="h-16 w-full rounded-[6px]" />
							{/each}
						</div>
					{:else if adminVideos.length === 0}
						<div class="py-16 text-center">
							<Film class="mx-auto mb-3 h-10 w-10 text-muted-foreground opacity-40" />
							<p class="text-sm font-semibold text-foreground">No videos match your criteria</p>
							<p class="text-xs text-muted-foreground mt-1">Try modifying your search or filters.</p>
						</div>
					{:else if videosQuery.data}
						<div class="overflow-x-auto">
							<table class="w-full text-left text-xs">
								<thead class="border-b bg-muted/40 font-semibold text-muted-foreground">
									<tr>
										<th class="p-3.5">Video</th>
										<th class="p-3.5">Uploader</th>
										<th class="p-3.5">Views</th>
										<th class="p-3.5">Classification</th>
										<th class="p-3.5">Visibility</th>
										<th class="p-3.5">Streamtape Status</th>
										<th class="p-3.5">Refreshed</th>
										<th class="p-3.5 text-right">Actions</th>
									</tr>
								</thead>
								<tbody class="divide-y divide-border/60">
									{#each adminVideos as v (v.id)}
										<tr class="transition-colors hover:bg-muted/30">
											<!-- Video Info -->
											<td class="p-3.5 min-w-[260px] max-w-[340px]">
												<div class="flex items-center gap-3">
													<div class="relative h-12 w-20 shrink-0 overflow-hidden rounded-[6px] bg-black">
														{#if v.thumbnailUrl}
															<img src={v.thumbnailUrl} alt="" class="h-full w-full object-cover" />
														{:else}
															<div class="flex h-full w-full items-center justify-center text-muted-foreground">
																<Film class="h-4 w-4 opacity-40" />
															</div>
														{/if}
														{#if v.isShort}
															<span class="absolute bottom-1 right-1 rounded bg-black/80 px-1 text-[9px] font-semibold text-white">Short</span>
														{/if}
													</div>
													<div class="min-w-0 flex-1">
														<a
															href="/watch/{v.fileId || v.id}"
															target="_blank"
															class="line-clamp-1 font-semibold text-foreground hover:text-primary transition-colors"
															title={v.title}
														>
															{v.title}
														</a>
														<p class="text-[10px] text-muted-foreground font-mono mt-0.5">
															{v.fileId} • {v.category || 'Other'}
														</p>
													</div>
												</div>
											</td>

											<!-- Uploader -->
											<td class="p-3.5 whitespace-nowrap">
												<div class="flex items-center gap-2">
													<img
														src={resolveAvatar(v.uploader?.avatar, v.uploader?.username)}
														alt=""
														class="h-6 w-6 rounded-full object-cover bg-muted"
													/>
													<span class="font-medium text-foreground">{v.uploader?.username || 'Unknown'}</span>
												</div>
											</td>

											<!-- Views -->
											<td class="p-3.5 whitespace-nowrap font-medium text-muted-foreground">
												{formatNumber(v.views)}
											</td>

											<!-- Classification Toggle Button -->
											<td class="p-3.5 whitespace-nowrap">
												<button
													type="button"
													disabled={updatingVideoId === v.id}
													onclick={() => toggleVideoAdult(v.id, v.isAdult)}
													class="inline-flex items-center gap-1.5 rounded-[6px] px-2.5 py-1 text-[11px] font-semibold transition-all select-none {v.isAdult ? 'border border-rose-500/40 bg-rose-500/15 text-rose-500 hover:bg-rose-500/25' : 'border border-emerald-500/40 bg-emerald-500/15 text-emerald-500 hover:bg-emerald-500/25'}"
													title="Click to toggle adult status"
												>
													{#if updatingVideoId === v.id}
														<Loader2 class="h-3 w-3 animate-spin" />
													{:else if v.isAdult}
														<span>🔞 18+ Adult</span>
													{:else}
														<span>🛡️ Safe</span>
													{/if}
												</button>
											</td>

											<!-- Visibility Selector -->
											<td class="p-3.5 whitespace-nowrap">
												<select
													value={v.visibility || 'public'}
													onchange={(e) => changeVideoVisibility(v.id, e.currentTarget.value)}
													disabled={updatingVideoId === v.id}
													class="rounded-[6px] border border-border bg-background px-2 py-1 text-[11px] font-medium focus:outline-none"
												>
													<option value="public">Public</option>
													<option value="unlisted">Unlisted</option>
													<option value="private">Private</option>
												</select>
											</td>

											<!-- Streamtape Status -->
											<td class="p-3.5 whitespace-nowrap">
												{#if v.streamtapeStatus === 'active'}
													<span class="inline-flex items-center gap-1 rounded-[6px] bg-emerald-500/15 px-2 py-0.5 text-[10px] font-semibold text-emerald-400">
														<span class="h-1.5 w-1.5 rounded-full bg-emerald-400"></span> Active
													</span>
												{:else if v.streamtapeStatus === 'dead'}
													<span class="inline-flex items-center gap-1 rounded-[6px] bg-destructive/15 px-2 py-0.5 text-[10px] font-semibold text-destructive">
														<span class="h-1.5 w-1.5 rounded-full bg-destructive"></span> Dead
													</span>
												{:else}
													<span class="inline-flex items-center gap-1 rounded-[6px] bg-amber-500/15 px-2 py-0.5 text-[10px] font-semibold text-amber-400">
														<span class="h-1.5 w-1.5 rounded-full bg-amber-400"></span> Pending
													</span>
												{/if}
											</td>

											<!-- Last Refreshed -->
											<td class="p-3.5 whitespace-nowrap text-muted-foreground text-[11px]">
												{formatDate(v.lastRefreshedAt || v.createdAt)}
											</td>

											<!-- Actions -->
											<td class="p-3.5 text-right whitespace-nowrap">
												<div class="inline-flex items-center gap-1">
													{#if !v.isAdult}
														<button
															type="button"
															onclick={() => (tmdbMatchVideo = v)}
															class="rounded-[6px] p-1.5 text-muted-foreground hover:bg-muted hover:text-foreground transition-colors"
															title="Match with TMDB"
															aria-label="Match with TMDB"
														>
															<Search class="h-4 w-4" />
														</button>
													{/if}
													<a
														href="/watch/{v.fileId || v.id}"
														target="_blank"
														class="rounded-[6px] p-1.5 text-muted-foreground hover:bg-muted hover:text-foreground transition-colors"
														title="Watch Video"
													>
														<ExternalLink class="h-4 w-4" />
													</a>
													<button
														type="button"
														disabled={deletingVideoId === v.id}
														onclick={() => deleteVideo(v.id, v.title)}
														class="rounded-[6px] p-1.5 text-destructive/80 hover:bg-destructive/10 hover:text-destructive transition-colors"
														title="Delete Video"
													>
														{#if deletingVideoId === v.id}
															<Loader2 class="h-4 w-4 animate-spin" />
														{:else}
															<Trash2 class="h-4 w-4" />
														{/if}
													</button>
												</div>
											</td>
										</tr>
									{/each}
								</tbody>
							</table>
						</div>

						<div class="flex flex-col items-center gap-2 border-t p-3 text-xs text-muted-foreground">
							<span>Showing {adminVideos.length} of {adminVideosTotal} videos</span>
							{#if videosQuery.hasNextPage}
								<div
									use:infiniteScroll={() => {
										if (videosQuery.hasNextPage && !videosQuery.isFetchingNextPage) {
											videosQuery.fetchNextPage();
										}
									}}
									class="flex items-center justify-center py-2"
								>
									{#if videosQuery.isFetchingNextPage}
										<span class="inline-flex items-center gap-2">
											<Loader2 class="h-4 w-4 animate-spin" />
											Loading more videos
										</span>
									{/if}
								</div>
							{/if}
						</div>
					{/if}
				</div>
			</div>
		{/if}

		<!-- ================= TAB 3: USER MANAGEMENT ================= -->
		{#if activeTab === 'users'}
			<div class="space-y-4">
				<!-- Search -->
				<div class="flex items-center gap-3 rounded-[6px] border border-border/80 bg-card p-4">
					<div class="relative flex-1">
						<Search class="pointer-events-none absolute top-1/2 left-3 h-4 w-4 -translate-y-1/2 text-muted-foreground" />
						<input
							type="text"
							value={userSearch}
							oninput={handleUserSearchInput}
							placeholder="Search users by username or email address..."
							class="w-full rounded-[6px] border border-border bg-background py-2 pr-4 pl-9 text-sm focus:ring-2 focus:ring-primary/20 focus:outline-none"
						/>
					</div>
				</div>

				<!-- Users Table -->
				<div class="overflow-hidden rounded-[6px] border border-border/80 bg-card">
					{#if usersQuery.isPending}
						<div class="p-8 space-y-3">
							{#each Array(5) as _}
								<Skeleton class="h-14 w-full rounded-[6px]" />
							{/each}
						</div>
					{:else if adminUsers.length === 0}
						<div class="py-16 text-center">
							<Users class="mx-auto mb-3 h-10 w-10 text-muted-foreground opacity-40" />
							<p class="text-sm font-semibold text-foreground">No users found</p>
						</div>
					{:else if usersQuery.data}
						<div class="overflow-x-auto">
							<table class="w-full text-left text-xs">
								<thead class="border-b bg-muted/40 font-semibold text-muted-foreground">
									<tr>
										<th class="p-3.5">User</th>
										<th class="p-3.5">Email</th>
										<th class="p-3.5">Role</th>
										<th class="p-3.5">18+ Preference</th>
										<th class="p-3.5">Uploads</th>
										<th class="p-3.5">Subscribers</th>
										<th class="p-3.5">Joined</th>
										<th class="p-3.5 text-right">Actions</th>
									</tr>
								</thead>
								<tbody class="divide-y divide-border/60">
									{#each adminUsers as u (u.id)}
										<tr class="transition-colors hover:bg-muted/30">
											<!-- User Profile -->
											<td class="p-3.5 whitespace-nowrap">
												<div class="flex items-center gap-2.5">
													<img
														src={resolveAvatar(u.avatar, u.username)}
														alt=""
														class="h-7 w-7 rounded-full object-cover bg-muted"
													/>
													<span class="font-semibold text-foreground">{u.username}</span>
												</div>
											</td>

											<!-- Email -->
											<td class="p-3.5 whitespace-nowrap text-muted-foreground font-mono">
												{u.email}
											</td>

											<!-- Admin Status -->
											<td class="p-3.5 whitespace-nowrap">
												{#if u.isAdmin}
													<span class="inline-flex items-center gap-1 rounded-[6px] bg-amber-500/15 border border-amber-500/30 px-2.5 py-0.5 text-[10px] font-semibold text-amber-500">
														<Crown class="h-3 w-3" /> Administrator
													</span>
												{:else}
													<span class="inline-flex items-center rounded-[6px] bg-muted px-2.5 py-0.5 text-[10px] font-medium text-muted-foreground">
														Member
													</span>
												{/if}
											</td>

											<!-- 18+ Access Enabled -->
											<td class="p-3.5 whitespace-nowrap">
												{#if u.showAdultContent}
													<span class="inline-flex items-center gap-1 rounded-[6px] bg-rose-500/15 px-2 py-0.5 text-[10px] font-semibold text-rose-500">
														18+ Enabled
													</span>
												{:else}
													<span class="text-muted-foreground text-[11px]">Safe Mode</span>
												{/if}
											</td>

											<!-- Video Count -->
											<td class="p-3.5 whitespace-nowrap font-medium text-muted-foreground">
												{formatNumber(u.videoCount)}
											</td>

											<!-- Subscriber Count -->
											<td class="p-3.5 whitespace-nowrap font-medium text-muted-foreground">
												{formatNumber(u.subscriberCount)}
											</td>

											<!-- Joined Date -->
											<td class="p-3.5 whitespace-nowrap text-muted-foreground text-[11px]">
												{formatDate(u.createdAt)}
											</td>

											<!-- Actions -->
											<td class="p-3.5 text-right whitespace-nowrap">
												<div class="inline-flex items-center gap-1">
													<!-- Promote / Demote -->
													<Button
														variant="outline"
														size="sm"
														disabled={updatingUserId === u.id || u.id === userState.user?.id}
														onclick={() => toggleUserAdmin(u.id, u.isAdmin, u.username)}
														class="rounded-[6px] text-[10px] h-7 px-2 font-semibold {u.isAdmin ? 'text-destructive hover:bg-destructive/10' : 'text-amber-500 hover:bg-amber-500/10'}"
													>
														{#if updatingUserId === u.id}
															<Loader2 class="h-3 w-3 animate-spin" />
														{:else if u.isAdmin}
															Demote
														{:else}
															Make Admin
														{/if}
													</Button>

													<!-- View Profile Link -->
													<a
														href="/profile/{u.username}"
														target="_blank"
														class="rounded-[6px] p-1.5 text-muted-foreground hover:bg-muted hover:text-foreground transition-colors"
														title="View Profile"
													>
														<ExternalLink class="h-4 w-4" />
													</a>

													<!-- Delete User -->
													<button
														type="button"
														disabled={deletingUserId === u.id || u.id === userState.user?.id}
														onclick={() => deleteUser(u.id, u.username)}
														class="rounded-[6px] p-1.5 text-destructive/80 hover:bg-destructive/10 hover:text-destructive transition-colors disabled:opacity-30"
														title="Delete User Account"
													>
														{#if deletingUserId === u.id}
															<Loader2 class="h-4 w-4 animate-spin" />
														{:else}
															<Trash2 class="h-4 w-4" />
														{/if}
													</button>
												</div>
											</td>
										</tr>
									{/each}
								</tbody>
							</table>
						</div>

						<div class="flex flex-col items-center gap-2 border-t p-3 text-xs text-muted-foreground">
							<span>Showing {adminUsers.length} of {adminUsersTotal} users</span>
							{#if usersQuery.hasNextPage}
								<div
									use:infiniteScroll={() => {
										if (usersQuery.hasNextPage && !usersQuery.isFetchingNextPage) {
											usersQuery.fetchNextPage();
										}
									}}
									class="flex items-center justify-center py-2"
								>
									{#if usersQuery.isFetchingNextPage}
										<span class="inline-flex items-center gap-2">
											<Loader2 class="h-4 w-4 animate-spin" />
											Loading more users
										</span>
									{/if}
								</div>
							{/if}
						</div>
					{/if}
				</div>
			</div>
		{/if}

		<!-- ================= TAB 4: OPERATIONS & LIFECYCLE ================= -->
		{#if activeTab === 'operations'}
			<div class="grid grid-cols-1 gap-6 lg:grid-cols-2">
				<!-- Streamtape Renewal Operations -->
				<div class="space-y-5 rounded-[6px] border border-border/80 bg-card p-4 sm:p-6">
					<div class="flex items-center gap-3">
						<div class="rounded-[6px] bg-amber-500/15 p-2.5 text-amber-500">
							<RefreshCw class="h-6 w-6" />
						</div>
						<div>
							<h2 class="text-base font-semibold text-foreground">Streamtape 28-Day Remote Renewal</h2>
							<p class="text-xs text-muted-foreground">
								Clones files upstream on Streamtape to reset their 30-day inactivity timer and preserve them indefinitely.
							</p>
						</div>
					</div>

					<div class="rounded-[6px] border border-border/60 bg-muted/20 p-4 space-y-3">
						<div class="flex flex-wrap items-center justify-between gap-2 text-xs font-semibold">
							<span>Expiration Threshold (Days)</span>
							<select
								bind:value={refreshDaysThreshold}
								class="rounded-[6px] border border-border bg-background px-2.5 py-1 text-xs"
							>
								<option value={7}>7 Days (Aggressive)</option>
								<option value={14}>14 Days (Standard)</option>
								<option value={28}>28 Days (Default)</option>
							</select>
						</div>

						<div class="flex flex-wrap items-center justify-between gap-2 text-xs font-semibold">
							<span>Batch Size Limit</span>
							<select
								bind:value={refreshBatchLimit}
								class="rounded-[6px] border border-border bg-background px-2.5 py-1 text-xs"
							>
								<option value={10}>10 Videos</option>
								<option value={25}>25 Videos</option>
								<option value={50}>50 Videos</option>
							</select>
						</div>

						<Button
							onclick={runRefreshCycle}
							disabled={isRunningRefreshCycle}
							class="w-full rounded-[6px] bg-amber-600 hover:bg-amber-700 text-white font-semibold text-xs"
						>
							{#if isRunningRefreshCycle}
								<Loader2 class="mr-2 h-4 w-4 animate-spin" />
								<span>Running Auto-Refresh Worker...</span>
							{:else}
								<RefreshCw class="mr-2 h-4 w-4" />
								<span>Run Renewal Cycle Now</span>
							{/if}
						</Button>
					</div>

					<!-- Execution Output Box -->
					<div class="space-y-1.5">
						<span class="text-xs font-semibold text-muted-foreground">Operation Log</span>
						<div class="max-h-48 overflow-y-auto rounded-[6px] border border-border bg-black/80 p-3 font-mono text-[11px] text-zinc-300 space-y-1">
							{#if refreshCycleLogs.length === 0}
								<span class="text-zinc-600 italic">No cycle runs recorded in this session.</span>
							{:else}
								{#each refreshCycleLogs as logLine}
									<p class="leading-relaxed">{logLine}</p>
								{/each}
							{/if}
						</div>
					</div>
				</div>

				<!-- Cache & Diagnostic Controls -->
				<div class="space-y-5 rounded-[6px] border border-border/80 bg-card p-4 sm:p-6">
					<div class="flex items-center gap-3">
						<div class="rounded-[6px] bg-blue-500/15 p-2.5 text-blue-500">
							<Server class="h-6 w-6" />
						</div>
						<div>
							<h2 class="text-base font-semibold text-foreground">Cache & Infrastructure</h2>
							<p class="text-xs text-muted-foreground">
								Flush Valkey/Redis cache keys and view connected cloud microservice status.
							</p>
						</div>
					</div>

					<div class="space-y-3">
						<!-- Valkey Cache Flush -->
						<div class="flex flex-wrap items-center justify-between gap-3 rounded-[6px] border border-border/60 bg-muted/20 p-3.5 sm:p-4">
							<div class="space-y-0.5">
								<p class="text-xs font-semibold text-foreground">API Microcache (Valkey)</p>
								<p class="text-[11px] text-muted-foreground">Flushes search and feed query responses.</p>
							</div>
							<Button
								variant="outline"
								size="sm"
								onclick={flushApiCache}
								disabled={isFlushingCache}
								class="rounded-[6px] text-xs font-semibold"
							>
								{#if isFlushingCache}
									<Loader2 class="mr-1.5 h-3.5 w-3.5 animate-spin" />
								{:else}
									<Trash2 class="mr-1.5 h-3.5 w-3.5 text-destructive" />
								{/if}
								Flush Cache
							</Button>
						</div>

						<!-- OpenSearch Status -->
						<div class="flex flex-wrap items-center justify-between gap-3 rounded-[6px] border border-border/60 bg-muted/20 p-3.5 sm:p-4">
							<div class="space-y-0.5">
								<p class="text-xs font-semibold text-foreground">OpenSearch Search Cluster</p>
								<p class="text-[11px] text-muted-foreground">Fuzzy typo-tolerant full-text search indexing.</p>
							</div>
							<span class="inline-flex items-center gap-1.5 rounded-[6px] bg-emerald-500/15 px-3 py-1 text-xs font-semibold text-emerald-400">
								<span class="h-2 w-2 rounded-full bg-emerald-400"></span> Active
							</span>
						</div>

						<!-- PostgreSQL Database Status -->
						<div class="flex flex-wrap items-center justify-between gap-3 rounded-[6px] border border-border/60 bg-muted/20 p-3.5 sm:p-4">
							<div class="space-y-0.5">
								<p class="text-xs font-semibold text-foreground">PostgreSQL (Aiven Cloud)</p>
								<p class="text-[11px] text-muted-foreground">Trigram fuzzy index + relational persistence.</p>
							</div>
							<span class="inline-flex items-center gap-1.5 rounded-[6px] bg-emerald-500/15 px-3 py-1 text-xs font-semibold text-emerald-400">
								<span class="h-2 w-2 rounded-full bg-emerald-400"></span> Connected
							</span>
						</div>
					</div>
				</div>
			</div>

			<!-- TMDB Metadata Enrichment -->
			{#if true}
				{@const tm = tmdbStatusQuery.data}
				<div class="mt-6 space-y-5 rounded-[6px] border border-border/80 bg-card p-4 sm:p-6">
					<div class="flex flex-wrap items-start justify-between gap-4">
						<div class="flex items-center gap-3">
							<div class="rounded-[6px] bg-sky-500/15 p-2.5 text-sky-400">
								<Film class="h-6 w-6" />
							</div>
							<div>
								<div class="flex flex-wrap items-center gap-2">
									<h2 class="text-base font-semibold text-foreground">TMDB Metadata Enrichment</h2>
									<span class="inline-flex items-center gap-1.5 rounded-[6px] px-2.5 py-0.5 text-[11px] font-semibold {tm?.configured ? 'bg-emerald-500/15 text-emerald-400' : 'bg-zinc-500/15 text-zinc-400'}">
										{tm ? (tm.configured ? tm.credentialMode : 'not configured') : 'loading'}
									</span>
								</div>
								<p class="text-xs text-muted-foreground">
									Non-adult videos and playlists only. Sets canonical TMDB title, description, 16:9 thumbnail, tags, ratings, genres, cast, and episode info.
								</p>
							</div>
						</div>
					</div>

					{#if tm && !tm.configured}
						<div class="rounded-[6px] border border-amber-500/30 bg-amber-500/10 p-3 text-xs text-amber-300">
							Set <code>TMDB_READ_TOKEN</code> (recommended) or <code>TMDB_API_KEY</code> on the Rust backend to enable automatic enrichment and backfill.
						</div>
					{/if}

					<div class="grid grid-cols-2 gap-3 sm:grid-cols-3 lg:grid-cols-6">
						<div class="rounded-[6px] border border-border/60 bg-muted/20 p-3">
							<p class="text-[11px] text-muted-foreground">Videos Matched</p>
							<p class="mt-0.5 text-sm font-semibold text-emerald-400">{formatNumber(tm?.videos.matched)}</p>
						</div>
						<div class="rounded-[6px] border border-border/60 bg-muted/20 p-3">
							<p class="text-[11px] text-muted-foreground">Videos Pending</p>
							<p class="mt-0.5 text-sm font-semibold text-amber-400">{formatNumber(tm?.videos.pending)}</p>
						</div>
						<div class="rounded-[6px] border border-border/60 bg-muted/20 p-3">
							<p class="text-[11px] text-muted-foreground">Videos Unmatched</p>
							<p class="mt-0.5 text-sm font-semibold text-foreground">{formatNumber(tm?.videos.notFound)}</p>
						</div>
						<div class="rounded-[6px] border border-border/60 bg-muted/20 p-3">
							<p class="text-[11px] text-muted-foreground">Playlists Matched</p>
							<p class="mt-0.5 text-sm font-semibold text-emerald-400">{formatNumber(tm?.playlists.matched)}</p>
						</div>
						<div class="rounded-[6px] border border-border/60 bg-muted/20 p-3">
							<p class="text-[11px] text-muted-foreground">Playlists Pending</p>
							<p class="mt-0.5 text-sm font-semibold text-amber-400">{formatNumber(tm?.playlists.pending)}</p>
						</div>
						<div class="rounded-[6px] border border-border/60 bg-muted/20 p-3">
							<p class="text-[11px] text-muted-foreground">Playlists Unmatched</p>
							<p class="mt-0.5 text-sm font-semibold text-foreground">{formatNumber(tm?.playlists.notFound)}</p>
						</div>
					</div>

					<div class="flex flex-wrap items-center justify-between gap-3 rounded-[6px] border border-border/60 bg-muted/20 p-4">
						<div class="flex flex-wrap items-center gap-4 text-xs">
							<label class="flex items-center gap-2 font-semibold">
								<span>Batch size</span>
								<select
									bind:value={tmdbBackfillLimit}
									class="rounded-[6px] border border-border bg-background px-2.5 py-1 text-xs"
								>
									<option value={10}>10</option>
									<option value={25}>25</option>
									<option value={50}>50</option>
									<option value={100}>100</option>
								</select>
							</label>
							<label class="flex cursor-pointer items-center gap-2 font-medium text-foreground">
								<input
									type="checkbox"
									bind:checked={tmdbBackfillForce}
									class="h-4 w-4 rounded border-border accent-primary"
								/>
								Force re-match all
							</label>
						</div>

						<Button
							size="sm"
							onclick={runTmdbBackfill}
							disabled={isRunningTmdbBackfill || !tm?.configured}
							class="rounded-[6px] text-xs font-semibold"
						>
							{#if isRunningTmdbBackfill}
								<Loader2 class="mr-1.5 h-3.5 w-3.5 animate-spin" />
								Running Backfill...
							{:else}
								<RefreshCw class="mr-1.5 h-3.5 w-3.5" />
								Run TMDB Backfill
							{/if}
						</Button>
					</div>

					{#if tmdbBackfillLogs.length > 0}
						<div class="max-h-40 overflow-y-auto rounded-[6px] border border-border bg-black/80 p-3 font-mono text-[11px] text-zinc-300 space-y-1">
							{#each tmdbBackfillLogs as logLine}
								<p class="leading-relaxed">{logLine}</p>
							{/each}
						</div>
					{/if}
				</div>
			{/if}

			<!-- Forager MongoDB Sync Worker -->
			{#if true}
				{@const fg = foragerQuery.data}
				<div class="mt-6 space-y-5 rounded-[6px] border border-border/80 bg-card p-4 sm:p-6">
					<div class="flex flex-wrap items-start justify-between gap-4">
						<div class="flex items-center gap-3">
							<div class="rounded-[6px] bg-emerald-500/15 p-2.5 text-emerald-500">
								<Database class="h-6 w-6" />
							</div>
							<div>
								<div class="flex flex-wrap items-center gap-2">
									<h2 class="text-base font-semibold text-foreground">Forager — MongoDB Sync Worker</h2>
									<span class="inline-flex items-center gap-1.5 rounded-[6px] px-2.5 py-0.5 text-[11px] font-semibold tracking-wide {foragerPhaseBadge(fg?.phase)}">
										{#if fg?.running}
											<Loader2 class="h-3 w-3 animate-spin" />
										{/if}
										{fg?.phase || 'loading'}
									</span>
								</div>
								<p class="text-xs text-muted-foreground">
									{#if fg}
										Reads <code>{fg.sourceCollection}</code> (read-only), reconciles <code>{fg.trackingCollection}</code> every {fg.intervalMinutes}m, uploads sequentially.
									{:else}
										Loading Forager worker status...
									{/if}
								</p>
							</div>
						</div>

						<div class="flex flex-wrap items-center gap-2">
							<Button
								size="sm"
								onclick={() => foragerAction('run')}
								disabled={isForagerAction || !fg?.enabled || fg?.running || fg?.paused}
								class="rounded-[6px] bg-emerald-600 hover:bg-emerald-700 text-white text-xs font-semibold"
							>
								<Play class="mr-1.5 h-3.5 w-3.5" />
								Run Now
							</Button>
							<Button
								size="sm"
								variant="outline"
								onclick={() => foragerAction('stop')}
								disabled={isForagerAction || !fg?.running}
								class="rounded-[6px] text-xs font-semibold"
							>
								<Square class="mr-1.5 h-3.5 w-3.5" />
								Stop Cycle
							</Button>
							<Button
								size="sm"
								variant="outline"
								onclick={() => foragerAction('pause', { paused: !fg?.paused })}
								disabled={isForagerAction || !fg?.enabled}
								class="rounded-[6px] text-xs font-semibold"
							>
								{#if fg?.paused}
									<Play class="mr-1.5 h-3.5 w-3.5 text-emerald-500" />
									Resume
								{:else}
									<Pause class="mr-1.5 h-3.5 w-3.5 text-amber-500" />
									Pause
								{/if}
							</Button>
						</div>
					</div>

					{#if fg && !fg.enabled}
						<div class="rounded-[6px] border border-amber-500/30 bg-amber-500/10 p-3 text-xs text-amber-300">
							MONGO_URI is not configured on the backend. Set it and restart to enable Forager.
						</div>
					{/if}

					{#if fg?.progress}
						<div class="rounded-[6px] border border-border/60 bg-muted/20 p-3 flex flex-wrap items-center justify-between gap-2 text-xs">
							<span class="font-semibold text-foreground">
								Uploading {fg.progress.processed} / {fg.progress.total}
							</span>
							{#if fg.progress.remoteId}
								<span class="font-mono text-[11px] text-muted-foreground">
									remote_id: {fg.progress.remoteId}
								</span>
							{/if}
						</div>
					{/if}

					{#if fg?.lastError}
						<div class="rounded-[6px] border border-destructive/40 bg-destructive/10 p-3 text-xs text-destructive">
							Last error: {fg.lastError}
						</div>
					{/if}

					<div class="grid grid-cols-2 gap-3 sm:grid-cols-3 lg:grid-cols-6">
						<div class="rounded-[6px] border border-border/60 bg-muted/20 p-3">
							<p class="text-[11px] text-muted-foreground">Last Run</p>
							<p class="mt-0.5 text-xs font-semibold text-foreground">
								{fg?.lastFinishedAt ? formatDateTime(fg.lastFinishedAt) : fg?.lastStartedAt ? formatDateTime(fg.lastStartedAt) : 'Never'}
							</p>
						</div>
						<div class="rounded-[6px] border border-border/60 bg-muted/20 p-3">
							<p class="text-[11px] text-muted-foreground">Next Run</p>
							<p class="mt-0.5 text-xs font-semibold text-foreground">
								{fg?.nextRunAt ? formatDateTime(fg.nextRunAt) : fg?.running ? 'Running now' : '—'}
							</p>
						</div>
						<div class="rounded-[6px] border border-border/60 bg-muted/20 p-3">
							<p class="text-[11px] text-muted-foreground">Platform Unique</p>
							<p class="mt-0.5 text-sm font-semibold text-foreground">{formatNumber(fg?.lastCycle?.platformUnique)}</p>
						</div>
						<div class="rounded-[6px] border border-border/60 bg-muted/20 p-3">
							<p class="text-[11px] text-muted-foreground">Scanned / Pending</p>
							<p class="mt-0.5 text-sm font-semibold text-foreground">
								{formatNumber(fg?.lastCycle?.scannedLinks)} / {formatNumber(fg?.lastCycle?.pendingTitles)}
							</p>
						</div>
						<div class="rounded-[6px] border border-border/60 bg-muted/20 p-3">
							<p class="text-[11px] text-muted-foreground">Uploaded / Skipped</p>
							<p class="mt-0.5 text-sm font-semibold text-emerald-400">
								{formatNumber(fg?.lastCycle?.uploaded)} <span class="text-muted-foreground">/ {formatNumber(fg?.lastCycle?.skipped)}</span>
							</p>
						</div>
						<div class="rounded-[6px] border border-border/60 bg-muted/20 p-3">
							<p class="text-[11px] text-muted-foreground">Failed / Reconciled</p>
							<p class="mt-0.5 text-sm font-semibold {fg?.lastCycle?.failed ? 'text-destructive' : 'text-foreground'}">
								{formatNumber(fg?.lastCycle?.failed)}
								<span class="text-[11px] font-normal text-muted-foreground">
									(+{fg?.lastCycle?.reconciledInserted ?? 0}/-{fg?.lastCycle?.reconciledDeleted ?? 0})
								</span>
							</p>
						</div>
					</div>
				</div>
			{/if}

			<!-- Danger Zone: Wipe All Data -->
			<div class="mt-6 rounded-[6px] border border-destructive/40 bg-destructive/5 p-4 sm:p-6">
				<div class="mb-4 flex items-start justify-between gap-4">
					<div class="space-y-1">
						<div class="flex items-center gap-2 text-destructive">
							<AlertOctagon class="h-5 w-5" />
							<h3 class="text-base font-semibold">Danger Zone — Erase All Service Data</h3>
						</div>
						<p class="text-xs text-muted-foreground">
							Clears records from Kafka, PostgreSQL, OpenSearch, and Valkey in place. Schemas, index mappings, and Kafka topics are preserved. External Streamtape / FreeImage files are untouched.
						</p>
					</div>
				</div>

				<div class="space-y-4">
					<label class="flex items-center gap-2.5 text-xs font-medium text-foreground">
						<input
							type="checkbox"
							bind:checked={wipeKeepAdmins}
							class="h-4 w-4 rounded border-border accent-primary"
						/>
						Keep administrator accounts (recommended so you stay signed in)
					</label>

					<div class="flex flex-col gap-3 sm:flex-row sm:items-center">
						<Input
							type="text"
							placeholder="Type WIPE_ALL_DATA to confirm"
							bind:value={wipeConfirmText}
							disabled={isWipingAll}
							class="w-full rounded-[6px] border-destructive/40 bg-background font-mono text-xs sm:max-w-xs"
						/>
						<Button
							variant="destructive"
							onclick={wipeAllData}
							disabled={isWipingAll || wipeConfirmText.trim() !== 'WIPE_ALL_DATA'}
							class="rounded-[6px] text-xs font-semibold"
						>
							{#if isWipingAll}
								<Loader2 class="mr-1.5 h-3.5 w-3.5 animate-spin" />
								Wiping...
							{:else}
								<Trash2 class="mr-1.5 h-3.5 w-3.5" />
								Erase All Data
							{/if}
						</Button>
					</div>

					{#if wipeReport?.services}
						<div class="grid grid-cols-2 gap-2 pt-2 sm:grid-cols-4">
							{#each Object.entries(wipeReport.services) as [name, info]}
								{@const svc = info as { status: string; partitionsCleared?: number; docsDeleted?: number; error?: string }}
								<div class="rounded-[6px] border border-border/60 bg-background/70 p-3 text-xs">
									<div class="flex items-center justify-between">
										<span class="font-semibold capitalize">{name}</span>
										<span class="font-semibold {svc.status === 'ok' ? 'text-emerald-400' : svc.status === 'error' ? 'text-destructive' : 'text-muted-foreground'}">
											{svc.status}
										</span>
									</div>
									{#if svc.partitionsCleared !== undefined}
										<p class="mt-1 text-[11px] text-muted-foreground">{svc.partitionsCleared} partition(s)</p>
									{:else if svc.docsDeleted !== undefined}
										<p class="mt-1 text-[11px] text-muted-foreground">{svc.docsDeleted} doc(s) deleted</p>
									{:else if svc.error}
										<p class="mt-1 truncate text-[11px] text-destructive" title={svc.error}>{svc.error}</p>
									{/if}
								</div>
							{/each}
						</div>
					{/if}
				</div>
			</div>
		{/if}

		<!-- ================= TAB 5: KILL SWITCHES & SUPERPOWERS ================= -->
		{#if activeTab === 'killswitches'}
			<div class="space-y-6">
				<!-- Threat & Posture Header Banner -->
				<div
					class="relative overflow-hidden rounded-[6px] border p-4 transition-all duration-150 sm:p-6 md:p-8 {countActiveKillSwitches(killSwitchesQuery.data) > 0 ? 'border-destructive/40 bg-[var(--surface)]' : 'border-emerald-500/30 bg-[var(--surface)]'}"
				>
					<div class="flex flex-col gap-5 md:flex-row md:items-center md:justify-between">
						<div class="space-y-2">
							<div
								class="inline-flex items-center gap-2 rounded-[6px] border px-3 py-1 text-xs font-semibold {countActiveKillSwitches(killSwitchesQuery.data) > 0 ? 'border-destructive/40 bg-destructive/20 text-destructive' : 'border-emerald-500/40 bg-emerald-500/15 text-emerald-400'}"
							>
								<Zap class="h-3.5 w-3.5" />
								<span>{countActiveKillSwitches(killSwitchesQuery.data) > 0 ? 'Emergency Lockdown State' : 'Normal Operational Posture'}</span>
							</div>
							<h2 class="text-2xl font-semibold tracking-tight text-foreground md:text-3xl">
								System Kill Switches & Superpowers
							</h2>
							<p class="max-w-2xl text-xs text-muted-foreground leading-relaxed md:text-sm">
								Zero-latency Valkey/Redis emergency enforcement synchronized with durable PostgreSQL persistence. Administrators automatically bypass all restrictions.
							</p>
						</div>

						<!-- Quick Bulk Action Controls -->
						<div class="flex flex-wrap items-center gap-2.5">
							<Button
								variant="outline"
								size="sm"
								disabled={isBulkOperating || countActiveKillSwitches(killSwitchesQuery.data) === 0}
								onclick={() => bulkSetKillSwitches(false)}
								class="rounded-[6px] border-emerald-500/40 text-emerald-400 hover:bg-emerald-500/15 text-xs font-semibold gap-2"
							>
								{#if isBulkOperating}
									<Loader2 class="h-3.5 w-3.5 animate-spin" />
								{:else}
									<CheckCircle2 class="h-3.5 w-3.5" />
								{/if}
								<span>Disarm All (Normalize)</span>
							</Button>
							<Button
								variant="destructive"
								size="sm"
								disabled={isBulkOperating}
								onclick={() => bulkSetKillSwitches(true)}
								class="rounded-[6px] text-xs font-semibold gap-2"
							>
								{#if isBulkOperating}
									<Loader2 class="h-3.5 w-3.5 animate-spin" />
								{:else}
									<AlertOctagon class="h-3.5 w-3.5" />
								{/if}
								<span>Emergency Total Lockdown</span>
							</Button>
						</div>
					</div>
				</div>

				<!-- Kill Switch Cards Grid -->
				{#if killSwitchesQuery.isPending}
					<div class="grid grid-cols-1 gap-6 md:grid-cols-2">
						{#each Array(4) as _}
							<Skeleton class="h-64 rounded-[6px]" />
						{/each}
					</div>
				{:else if killSwitchesQuery.isError}
					<div class="rounded-[6px] border border-destructive/30 bg-destructive/10 p-6 text-center">
						<AlertTriangle class="mx-auto h-8 w-8 text-destructive mb-2" />
						<p class="text-sm font-semibold text-destructive">Failed to load system kill switches</p>
						<Button
							variant="outline"
							size="sm"
							class="mt-3 rounded-[6px] text-xs"
							onclick={() => killSwitchesQuery.refetch()}
						>
							Retry
						</Button>
					</div>
				{:else}
					<div class="grid grid-cols-1 gap-6 md:grid-cols-2">
						<!-- Switch 1: Platform Maintenance Mode -->
						<div
							class="relative overflow-hidden rounded-[6px] border p-4 transition-all duration-150 sm:p-6 {isMaintenanceActive ? 'border-destructive/60 bg-destructive/10' : 'border-border/80 bg-card'}"
						>
							<div class="flex flex-wrap items-start justify-between gap-3">
								<div class="flex min-w-0 flex-1 items-center gap-3">
									<div class="shrink-0 rounded-[6px] p-2.5 sm:p-3 {isMaintenanceActive ? 'bg-destructive/20 text-destructive' : 'bg-muted text-muted-foreground'}">
										<Power class="h-5 w-5 sm:h-6 sm:w-6" />
									</div>
									<div class="min-w-0">
										<div class="flex flex-wrap items-center gap-2">
											<h3 class="text-base font-semibold text-foreground">Platform Maintenance Mode</h3>
											<span class="rounded-[6px] px-2 py-0.5 text-[10px] font-semibold {isMaintenanceActive ? 'bg-destructive/30 text-destructive border border-destructive/50' : 'bg-muted text-muted-foreground'}">
												{isMaintenanceActive ? 'Armed (503)' : 'Standby'}
											</span>
										</div>
										<p class="text-xs text-muted-foreground">Key: <code class="text-[11px] font-mono text-primary font-semibold">maintenance_mode</code></p>
									</div>
								</div>

								<!-- Custom Animated Switch Button -->
								<button
									type="button"
									role="switch"
									aria-checked={isMaintenanceActive}
									disabled={togglingKey === 'maintenance_mode'}
									onclick={() => toggleKillSwitch('maintenance_mode', isMaintenanceActive)}
									class="relative inline-flex h-8 w-16 shrink-0 cursor-pointer items-center rounded-[6px] border-2 border-transparent transition-colors duration-150 ease-in-out focus:outline-none focus:ring-2 focus:ring-destructive focus:ring-offset-2 disabled:cursor-not-allowed disabled:opacity-50 {isMaintenanceActive ? 'bg-destructive' : 'bg-muted-foreground/30'}"
								>
									{#if togglingKey === 'maintenance_mode'}
										<Loader2 class="mx-auto h-4 w-4 animate-spin text-foreground" />
									{:else}
										<span
											class="pointer-events-none inline-block h-6 w-6 transform rounded-[6px] bg-background ring-0 transition duration-150 ease-in-out {isMaintenanceActive ? 'translate-x-8 bg-destructive-foreground' : 'translate-x-1'}"
										></span>
									{/if}
								</button>
							</div>

							<p class="mt-4 text-xs leading-relaxed text-muted-foreground">
								Halts all non-admin mutation requests (POST/PUT/DELETE/PATCH) across the entire platform with an instant HTTP 503 Service Unavailable. Admin accounts retain full unrestricted access.
							</p>

							<div class="mt-5 space-y-2 rounded-[6px] border border-border/50 bg-background/50 p-3.5 text-[11px]">
								<div class="flex flex-wrap items-center justify-between gap-1">
									<span class="text-muted-foreground font-medium">Impact Severity:</span>
									<span class="font-semibold text-destructive">CRITICAL • Platform-wide</span>
								</div>
								<div class="flex flex-wrap items-center justify-between gap-1">
									<span class="text-muted-foreground font-medium">Enforcement Layer:</span>
									<span class="font-mono text-emerald-400 font-semibold">Valkey Microcache &lt;1ms</span>
								</div>
								<div class="flex flex-wrap items-center justify-between gap-1">
									<span class="text-muted-foreground font-medium">Last Modified:</span>
									<span class="text-foreground font-semibold">{formatDateTime(maintenance?.updated_at || maintenance?.updatedAt)} by {maintenance?.updated_by || maintenance?.updatedBy || 'system'}</span>
								</div>
							</div>
						</div>

						<!-- Switch 2: Emergency Upload Freeze -->
						<div
							class="relative overflow-hidden rounded-[6px] border p-4 transition-all duration-150 sm:p-6 {isUploadsActive ? 'border-amber-500/60 bg-amber-500/10 shadow-amber-500/10' : 'border-border/80 bg-card'}"
						>
							<div class="flex flex-wrap items-start justify-between gap-3">
								<div class="flex min-w-0 flex-1 items-center gap-3">
									<div class="shrink-0 rounded-[6px] p-2.5 sm:p-3 {isUploadsActive ? 'bg-amber-500/20 text-amber-500' : 'bg-muted text-muted-foreground'}">
										<Upload class="h-5 w-5 sm:h-6 sm:w-6" />
									</div>
									<div class="min-w-0">
										<div class="flex flex-wrap items-center gap-2">
											<h3 class="text-base font-semibold text-foreground">Emergency Upload Freeze</h3>
											<span class="rounded-[6px] px-2 py-0.5 text-[10px] font-semibold {isUploadsActive ? 'bg-amber-500/30 text-amber-500 border border-amber-500/50' : 'bg-muted text-muted-foreground'}">
												{isUploadsActive ? 'Frozen' : 'Normal'}
											</span>
										</div>
										<p class="text-xs text-muted-foreground">Key: <code class="text-[11px] font-mono text-primary font-semibold">freeze_uploads</code></p>
									</div>
								</div>

								<!-- Switch Button -->
								<button
									type="button"
									role="switch"
									aria-checked={isUploadsActive}
									disabled={togglingKey === 'freeze_uploads'}
									onclick={() => toggleKillSwitch('freeze_uploads', isUploadsActive)}
									class="relative inline-flex h-8 w-16 shrink-0 cursor-pointer items-center rounded-[6px] border-2 border-transparent transition-colors duration-150 ease-in-out focus:outline-none focus:ring-2 focus:ring-amber-500 focus:ring-offset-2 disabled:cursor-not-allowed disabled:opacity-50 {isUploadsActive ? 'bg-amber-500 shadow-amber-500/40' : 'bg-muted-foreground/30'}"
								>
									{#if togglingKey === 'freeze_uploads'}
										<Loader2 class="mx-auto h-4 w-4 animate-spin text-foreground" />
									{:else}
										<span
											class="pointer-events-none inline-block h-6 w-6 transform rounded-[6px] bg-background ring-0 transition duration-150 ease-in-out {isUploadsActive ? 'translate-x-8 bg-amber-950' : 'translate-x-1'}"
										></span>
									{/if}
								</button>
							</div>

							<p class="mt-4 text-xs leading-relaxed text-muted-foreground">
								Blocks all chunk-based video uploads, remote URL upload ingestions, and background upload workers immediately. Protects disk space and Streamtape quotas during floods.
							</p>

							<div class="mt-5 space-y-2 rounded-[6px] border border-border/50 bg-background/50 p-3.5 text-[11px]">
								<div class="flex flex-wrap items-center justify-between gap-1">
									<span class="text-muted-foreground font-medium">Impact Severity:</span>
									<span class="font-semibold text-amber-400">HIGH • Storage & Ingestion</span>
								</div>
								<div class="flex flex-wrap items-center justify-between gap-1">
									<span class="text-muted-foreground font-medium">Enforcement Layer:</span>
									<span class="font-mono text-emerald-400 font-semibold">Valkey Microcache &lt;1ms</span>
								</div>
								<div class="flex flex-wrap items-center justify-between gap-1">
									<span class="text-muted-foreground font-medium">Last Modified:</span>
									<span class="text-foreground font-semibold">{formatDateTime(uploads?.updated_at || uploads?.updatedAt)} by {uploads?.updated_by || uploads?.updatedBy || 'system'}</span>
								</div>
							</div>
						</div>

						<!-- Switch: Emergency Playback Freeze (Content Blackout) -->
						<div
							class="relative overflow-hidden rounded-[6px] border p-4 transition-all duration-150 sm:p-6 {isStreamingActive ? 'border-rose-600/60 bg-rose-600/10 shadow-rose-600/10' : 'border-border/80 bg-card'}"
						>
							<div class="flex flex-wrap items-start justify-between gap-3">
								<div class="flex min-w-0 flex-1 items-center gap-3">
									<div class="shrink-0 rounded-[6px] p-2.5 sm:p-3 {isStreamingActive ? 'bg-rose-600/20 text-rose-500' : 'bg-muted text-muted-foreground'}">
										<Film class="h-5 w-5 sm:h-6 sm:w-6" />
									</div>
									<div class="min-w-0">
										<div class="flex flex-wrap items-center gap-2">
											<h3 class="text-base font-semibold text-foreground">Emergency Playback Freeze</h3>
											<span class="rounded-[6px] px-2 py-0.5 text-[10px] font-semibold {isStreamingActive ? 'bg-rose-600/30 text-rose-400 border border-rose-600/50' : 'bg-muted text-muted-foreground'}">
												{isStreamingActive ? 'Blackout Active' : 'Normal'}
											</span>
										</div>
										<p class="text-xs text-muted-foreground">Key: <code class="text-[11px] font-mono text-primary font-semibold">freeze_streaming</code></p>
									</div>
								</div>

								<!-- Switch Button -->
								<button
									type="button"
									role="switch"
									aria-checked={isStreamingActive}
									disabled={togglingKey === 'freeze_streaming'}
									onclick={() => toggleKillSwitch('freeze_streaming', isStreamingActive)}
									class="relative inline-flex h-8 w-16 shrink-0 cursor-pointer items-center rounded-[6px] border-2 border-transparent transition-colors duration-150 ease-in-out focus:outline-none focus:ring-2 focus:ring-rose-500 focus:ring-offset-2 disabled:cursor-not-allowed disabled:opacity-50 {isStreamingActive ? 'bg-rose-600 shadow-rose-600/40' : 'bg-muted-foreground/30'}"
								>
									{#if togglingKey === 'freeze_streaming'}
										<Loader2 class="mx-auto h-4 w-4 animate-spin text-foreground" />
									{:else}
										<span
											class="pointer-events-none inline-block h-6 w-6 transform rounded-[6px] bg-background ring-0 transition duration-150 ease-in-out {isStreamingActive ? 'translate-x-8 bg-rose-950' : 'translate-x-1'}"
										></span>
									{/if}
								</button>
							</div>

							<p class="mt-4 text-xs leading-relaxed text-muted-foreground">
								Instantly halts all video stream resolution and embedded player delivery platform-wide. Halts CDN bandwidth and prevents viewing during critical emergencies. Admins retain full playback bypass.
							</p>

							<div class="mt-5 space-y-2 rounded-[6px] border border-border/50 bg-background/50 p-3.5 text-[11px]">
								<div class="flex flex-wrap items-center justify-between gap-1">
									<span class="text-muted-foreground font-medium">Impact Severity:</span>
									<span class="font-semibold text-rose-500">CRITICAL • Playback & CDN Stream</span>
								</div>
								<div class="flex flex-wrap items-center justify-between gap-1">
									<span class="text-muted-foreground font-medium">Enforcement Layer:</span>
									<span class="font-mono text-emerald-400 font-semibold">Valkey Microcache &lt;1ms</span>
								</div>
								<div class="flex flex-wrap items-center justify-between gap-1">
									<span class="text-muted-foreground font-medium">Last Modified:</span>
									<span class="text-foreground font-semibold">{formatDateTime(streaming?.updated_at || streaming?.updatedAt)} by {streaming?.updated_by || streaming?.updatedBy || 'system'}</span>
								</div>
							</div>
						</div>

						<!-- Switch 3: Registration Lockdown -->
						<div
							class="relative overflow-hidden rounded-[6px] border p-4 transition-all duration-150 sm:p-6 {isRegistrationActive ? 'border-cyan-500/60 bg-cyan-500/10 shadow-cyan-500/10' : 'border-border/80 bg-card'}"
						>
							<div class="flex flex-wrap items-start justify-between gap-3">
								<div class="flex min-w-0 flex-1 items-center gap-3">
									<div class="shrink-0 rounded-[6px] p-2.5 sm:p-3 {isRegistrationActive ? 'bg-cyan-500/20 text-cyan-500' : 'bg-muted text-muted-foreground'}">
										<Lock class="h-5 w-5 sm:h-6 sm:w-6" />
									</div>
									<div class="min-w-0">
										<div class="flex flex-wrap items-center gap-2">
											<h3 class="text-base font-semibold text-foreground">Registration Lockdown</h3>
											<span class="rounded-[6px] px-2 py-0.5 text-[10px] font-semibold {isRegistrationActive ? 'bg-cyan-500/30 text-cyan-400 border border-cyan-500/50' : 'bg-muted text-muted-foreground'}">
												{isRegistrationActive ? 'Locked' : 'Open'}
											</span>
										</div>
										<p class="text-xs text-muted-foreground">Key: <code class="text-[11px] font-mono text-primary font-semibold">freeze_registration</code></p>
									</div>
								</div>

								<!-- Switch Button -->
								<button
									type="button"
									role="switch"
									aria-checked={isRegistrationActive}
									disabled={togglingKey === 'freeze_registration'}
									onclick={() => toggleKillSwitch('freeze_registration', isRegistrationActive)}
									class="relative inline-flex h-8 w-16 shrink-0 cursor-pointer items-center rounded-[6px] border-2 border-transparent transition-colors duration-150 ease-in-out focus:outline-none focus:ring-2 focus:ring-cyan-500 focus:ring-offset-2 disabled:cursor-not-allowed disabled:opacity-50 {isRegistrationActive ? 'bg-cyan-500 shadow-cyan-500/40' : 'bg-muted-foreground/30'}"
								>
									{#if togglingKey === 'freeze_registration'}
										<Loader2 class="mx-auto h-4 w-4 animate-spin text-foreground" />
									{:else}
										<span
											class="pointer-events-none inline-block h-6 w-6 transform rounded-[6px] bg-background ring-0 transition duration-150 ease-in-out {isRegistrationActive ? 'translate-x-8 bg-cyan-950' : 'translate-x-1'}"
										></span>
									{/if}
								</button>
							</div>

							<p class="mt-4 text-xs leading-relaxed text-muted-foreground">
								Closes new account registration routes instantly. Existing accounts can continue to log in and authenticate normally without disruption.
							</p>

							<div class="mt-5 space-y-2 rounded-[6px] border border-border/50 bg-background/50 p-3.5 text-[11px]">
								<div class="flex flex-wrap items-center justify-between gap-1">
									<span class="text-muted-foreground font-medium">Impact Severity:</span>
									<span class="font-semibold text-cyan-400">MODERATE • User Onboarding</span>
								</div>
								<div class="flex items-center justify-between">
									<span class="text-muted-foreground font-mono text-emerald-400 font-semibold">Valkey Microcache &lt;1ms</span>
								</div>
								<div class="flex flex-wrap items-center justify-between gap-1">
									<span class="text-muted-foreground font-medium">Last Modified:</span>
									<span class="text-foreground font-semibold">{formatDateTime(reg?.updated_at || reg?.updatedAt)} by {reg?.updated_by || reg?.updatedBy || 'system'}</span>
								</div>
							</div>
						</div>

						<!-- Switch 4: Commenting Freeze -->
						<div
							class="relative overflow-hidden rounded-[6px] border p-4 transition-all duration-150 sm:p-6 {isCommentsActive ? 'border-purple-500/60 bg-purple-500/10 shadow-purple-500/10' : 'border-border/80 bg-card'}"
						>
							<div class="flex flex-wrap items-start justify-between gap-3">
								<div class="flex min-w-0 flex-1 items-center gap-3">
									<div class="shrink-0 rounded-[6px] p-2.5 sm:p-3 {isCommentsActive ? 'bg-purple-500/20 text-purple-400' : 'bg-muted text-muted-foreground'}">
										<MessageSquare class="h-5 w-5 sm:h-6 sm:w-6" />
									</div>
									<div class="min-w-0">
										<div class="flex flex-wrap items-center gap-2">
											<h3 class="text-base font-semibold text-foreground">Commenting Freeze</h3>
											<span class="rounded-[6px] px-2 py-0.5 text-[10px] font-semibold {isCommentsActive ? 'bg-purple-500/30 text-purple-400 border border-purple-500/50' : 'bg-muted text-muted-foreground'}">
												{isCommentsActive ? 'Frozen' : 'Active'}
											</span>
										</div>
										<p class="text-xs text-muted-foreground">Key: <code class="text-[11px] font-mono text-primary font-semibold">freeze_comments</code></p>
									</div>
								</div>

								<!-- Switch Button -->
								<button
									type="button"
									role="switch"
									aria-checked={isCommentsActive}
									disabled={togglingKey === 'freeze_comments'}
									onclick={() => toggleKillSwitch('freeze_comments', isCommentsActive)}
									class="relative inline-flex h-8 w-16 shrink-0 cursor-pointer items-center rounded-[6px] border-2 border-transparent transition-colors duration-150 ease-in-out focus:outline-none focus:ring-2 focus:ring-purple-500 focus:ring-offset-2 disabled:cursor-not-allowed disabled:opacity-50 {isCommentsActive ? 'bg-purple-500 shadow-purple-500/40' : 'bg-muted-foreground/30'}"
								>
									{#if togglingKey === 'freeze_comments'}
										<Loader2 class="mx-auto h-4 w-4 animate-spin text-foreground" />
									{:else}
										<span
											class="pointer-events-none inline-block h-6 w-6 transform rounded-[6px] bg-background ring-0 transition duration-150 ease-in-out {isCommentsActive ? 'translate-x-8 bg-purple-950' : 'translate-x-1'}"
										></span>
									{/if}
								</button>
							</div>

							<p class="mt-4 text-xs leading-relaxed text-muted-foreground">
								Temporarily disables adding new comments or replies across all videos. Existing comments remain visible. Used to neutralize bot raids or targeted harassment spikes.
							</p>

							<div class="mt-5 space-y-2 rounded-[6px] border border-border/50 bg-background/50 p-3.5 text-[11px]">
								<div class="flex flex-wrap items-center justify-between gap-1">
									<span class="text-muted-foreground font-medium">Impact Severity:</span>
									<span class="font-semibold text-purple-400">MODERATE • Community Interactivity</span>
								</div>
								<div class="flex flex-wrap items-center justify-between gap-1">
									<span class="text-muted-foreground font-medium">Enforcement Layer:</span>
									<span class="font-mono text-emerald-400 font-semibold">Valkey Microcache &lt;1ms</span>
								</div>
								<div class="flex flex-wrap items-center justify-between gap-1">
									<span class="text-muted-foreground font-medium">Last Modified:</span>
									<span class="text-foreground font-semibold">{formatDateTime(comments?.updated_at || comments?.updatedAt)} by {comments?.updated_by || comments?.updatedBy || 'system'}</span>
								</div>
							</div>
						</div>
					</div>
				{/if}
			</div>
		{/if}
	</div>
{/if}

<Dialog bind:open={() => !!tmdbMatchVideo, (open) => { if (!open) tmdbMatchVideo = null; }}>
	<DialogContent class="max-h-[90dvh] w-[calc(100vw-1.5rem)] overflow-y-auto rounded-[6px] border border-[var(--border)] bg-[var(--surface)] p-4 text-[var(--text)] sm:max-w-[600px] sm:p-6">
		<DialogHeader>
			<DialogTitle class="text-base font-semibold">Match video with TMDB</DialogTitle>
			<DialogDescription class="text-xs text-[var(--text-2)]">
				{tmdbMatchVideo?.title || 'Search TMDB and apply canonical title, description, thumbnail, and tags.'}
			</DialogDescription>
		</DialogHeader>
		{#if tmdbMatchVideo}
			<TmdbPicker
				videoId={tmdbMatchVideo.id}
				initialQuery={tmdbMatchVideo.title}
				hasDescription={!!tmdbMatchVideo.description?.trim()}
				onApplied={(applied) => {
					showToast(`Matched "${applied.title}" via TMDB.`);
					tmdbMatchVideo = null;
					queryClient.invalidateQueries({ queryKey: ['admin', 'videos'] });
					queryClient.invalidateQueries({ queryKey: ['admin', 'tmdb-status'] });
					queryClient.invalidateQueries({ queryKey: ['video'] });
				}}
			/>
		{/if}
	</DialogContent>
</Dialog>
