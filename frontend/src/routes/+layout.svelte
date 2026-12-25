<script lang="ts">
	import '../app.css';
	import { onMount, onDestroy } from 'svelte';
	import { goto, pushState, onNavigate } from '$app/navigation';
	import { page } from '$app/state';
	import {
		Sun,
		Moon,
		Search,
		User,
		LogOut,
		Home,
		PlaySquare,
		Clock,
		ListVideo,
		Menu,
		Plus,
		Smartphone,
		Video,
		BarChart2,
		Bell,
		Shield,
		Settings,
		ArrowLeft,
		Bookmark,
		ShieldCheck
	} from 'lucide-svelte';
	import { fetchApi, setAuthToken } from '#lib/postbox';
	import { resolveAvatar } from '#lib/avatar';
	import { ResidentState, setResident } from '#lib/resident.svelte';
	import { ContentModeState, setContentModeCtx } from '#lib/gatekeeper.svelte';
	import { MiniPlayerState, setMiniPlayer } from '#lib/player.svelte';
	import NotificationBell from '#lib/components/ChimeBell.svelte';
	import SearchAutocomplete from '#lib/components/SniffBar.svelte';
	import AdultConsentModal from '#lib/components/VelvetCurtain.svelte';
	import MiniPlayerHost from '#lib/components/MiniPlayerHost.svelte';

	import { QueryClient, QueryClientProvider } from '@tanstack/svelte-query';

	let { children } = $props();
	const userState = setResident(new ResidentState());
	const contentModeState = setContentModeCtx(new ContentModeState());
	const miniPlayer = setMiniPlayer(new MiniPlayerState());
	let isDark = $state(true);
	let isSidebarOpen = $state(false);
	let isSidebarCollapsed = $state(false);
	let isConsentModalOpen = $derived(!!page.state.showConsentModal);

	function openConsentModal() {
		pushState('', { ...page.state, showConsentModal: true });
	}

	function closeConsentModal() {
		if (page.state.showConsentModal) history.back();
	}

	let isMobileSearchOpen = $state(false);
	let currentPath = $derived(page.url.pathname);

	function isActive(href: string) {
		return href === '/' ? currentPath === '/' : currentPath.startsWith(href);
	}

	interface SystemStatus {
		status: string;
		maintenance_mode?: boolean;
		maintenanceMode?: boolean;
		freeze_uploads?: boolean;
		freezeUploads?: boolean;
		freeze_registration?: boolean;
		freezeRegistration?: boolean;
		freeze_comments?: boolean;
		freezeComments?: boolean;
		freeze_streaming?: boolean;
		freezeStreaming?: boolean;
	}

	let systemStatus = $state<SystemStatus | null>(null);
	let statusInterval: ReturnType<typeof setInterval> | null = null;

	async function fetchSystemStatus() {
		try {
			const res = await fetchApi('/system/status');
			systemStatus = res;
		} catch {
			// Ignore background poll errors
		}
	}

	const queryClient = new QueryClient({
		defaultOptions: {
			queries: {
				staleTime: 1000 * 60 * 5,
				refetchOnWindowFocus: false
			}
		}
	});

	onMount(async () => {
		try {
			isSidebarCollapsed = localStorage.getItem('aurahub_sidebar_collapsed') === 'true';
		} catch {}

		if (
			localStorage.theme === 'dark' ||
			(!('theme' in localStorage) && window.matchMedia('(prefers-color-scheme: dark)').matches)
		) {
			isDark = true;
			document.documentElement.classList.add('dark');
		} else {
			isDark = false;
			document.documentElement.classList.remove('dark');
		}

		contentModeState.init();

		const conn = (navigator as Navigator & { connection?: { saveData?: boolean; effectiveType?: string } })
			.connection;
		if (conn?.saveData || conn?.effectiveType === 'slow-2g' || conn?.effectiveType === '2g') {
			document.body.dataset.sveltekitPreloadData = 'off';
		} else if (window.matchMedia('(hover: hover) and (pointer: fine)').matches) {
			document.body.dataset.sveltekitPreloadData = 'hover';
		}

		fetchSystemStatus();
		statusInterval = setInterval(fetchSystemStatus, 15000);

		try {
			const data = await fetchApi('/auth/me');
			userState.setUser(data);
			if (!data?.showAdultContent && contentModeState.isAdult) {
				contentModeState.setMode(false);
			}
		} catch {
			setAuthToken(null);
			userState.clearUser();
			if (contentModeState.isAdult) {
				contentModeState.setMode(false);
			}
		}
	});

	onDestroy(() => {
		if (statusInterval) clearInterval(statusInterval);
	});

	onNavigate((navigation) => {
		if (navigation.to?.url.pathname.startsWith('/shorts') && miniPlayer.track) {
			miniPlayer.close();
		}
		if (
			typeof document === 'undefined' ||
			!document.startViewTransition ||
			window.matchMedia('(prefers-reduced-motion: reduce)').matches ||
			navigation.from?.url.pathname === navigation.to?.url.pathname
		) {
			return;
		}
		return new Promise((resolve) => {
			document.startViewTransition(async () => {
				resolve();
				await navigation.complete;
			});
		});
	});

	function toggleTheme() {
		isDark = !isDark;
		if (isDark) {
			document.documentElement.classList.add('dark');
			localStorage.theme = 'dark';
		} else {
			document.documentElement.classList.remove('dark');
			localStorage.theme = 'light';
		}
	}

	function handleToggleContentMode() {
		contentModeState.toggle(openConsentModal);
		if (!contentModeState.isAdult && miniPlayer.track?.isAdult) {
			miniPlayer.close();
		}
		queryClient.invalidateQueries();
	}

	function onConsentConfirmed() {
		contentModeState.setMode(true);
		queryClient.invalidateQueries();
	}

	function toggleDesktopSidebar() {
		isSidebarCollapsed = !isSidebarCollapsed;
		try {
			localStorage.setItem('aurahub_sidebar_collapsed', String(isSidebarCollapsed));
		} catch {}
	}

	async function handleLogout() {
		try {
			await Promise.allSettled([
				fetchApi('/auth/logout', { method: 'POST' }),
				fetch('/login?/logout', { method: 'POST', body: new FormData() })
			]);
		} catch (err) {
			console.error(err);
		} finally {
			setAuthToken(null);
			userState.clearUser();
			miniPlayer.close();
			if (contentModeState.isAdult) contentModeState.setMode(false);
			queryClient.clear();
			await goto('/login', { invalidateAll: true });
		}
	}

	function navLinkClass(href: string) {
		const active = isActive(href);
		return `flex h-9 items-center gap-3 rounded-[6px] px-2.5 text-sm transition-colors duration-150 ${
			isSidebarCollapsed ? 'lg:w-10 lg:justify-center lg:px-0' : ''
		} ${
			active
				? 'bg-[var(--surface)] font-semibold text-[var(--text)]'
				: 'font-normal text-[var(--text)] hover:bg-[var(--surface)]'
		}`;
	}

	function iconClass(href: string) {
		return `h-[18px] w-[18px] shrink-0 ${isActive(href) ? 'text-[var(--accent)]' : 'text-[var(--text-2)]'}`;
	}
</script>

<QueryClientProvider client={queryClient}>
	<div class="flex min-h-[100dvh] flex-col bg-[var(--bg)] pb-14 text-[var(--text)] md:pb-0">
		<!-- System status banners (quiet, monochrome, sentence case) -->
		{#if systemStatus?.maintenance_mode || systemStatus?.maintenanceMode}
			<div class="border-b border-[var(--border)] bg-[var(--surface)] px-4 py-2 text-center text-xs text-[var(--text)]">
				<span class="font-semibold">Maintenance mode.</span>
				<span>Public changes are temporarily paused.</span>
				{#if userState.user?.isAdmin}
					<span class="ml-1.5 font-medium text-[var(--accent)]">Admin bypass active</span>
				{/if}
			</div>
		{:else if systemStatus?.freeze_streaming || systemStatus?.freezeStreaming}
			<div class="border-b border-[var(--border)] bg-[var(--surface)] px-4 py-2 text-center text-xs text-[var(--text)]">
				<span class="font-semibold">Playback paused.</span>
				<span>Video streaming is temporarily suspended.</span>
				{#if userState.user?.isAdmin}
					<span class="ml-1.5 font-medium text-[var(--accent)]">Admin bypass active</span>
				{/if}
			</div>
		{:else if systemStatus?.freeze_uploads || systemStatus?.freezeUploads}
			<div class="border-b border-[var(--border)] bg-[var(--surface)] px-4 py-2 text-center text-xs text-[var(--text)]">
				<span class="font-semibold">Uploads paused.</span>
				<span>Browsing and watching remain available.</span>
			</div>
		{/if}

		<!-- Top bar: search is the widest element -->
		<header class="sticky top-0 z-50 h-14 w-full border-b border-[var(--border)] bg-[var(--bg)] [view-transition-name:site-header]">
			<div class="flex h-full items-center gap-2 px-3 sm:gap-3 sm:px-4">
				{#if isMobileSearchOpen}
					<div class="flex w-full items-center gap-2 md:hidden">
						<button
							type="button"
							onclick={() => (isMobileSearchOpen = false)}
							class="flex h-9 w-9 shrink-0 cursor-pointer items-center justify-center rounded-[6px] text-[var(--text)] hover:bg-[var(--surface)]"
							aria-label="Close search"
						>
							<ArrowLeft class="h-[18px] w-[18px]" />
						</button>
						<SearchAutocomplete
							autofocus={true}
							placeholder="Search videos and channels"
							onSearchSubmitted={() => (isMobileSearchOpen = false)}
							class="flex-1"
						/>
					</div>
				{:else}
					<div class="flex shrink-0 items-center gap-1 sm:gap-2">
						<button
							type="button"
							onclick={() => (isSidebarOpen = !isSidebarOpen)}
							class="flex h-9 w-9 cursor-pointer items-center justify-center rounded-[6px] text-[var(--text)] transition-colors duration-150 hover:bg-[var(--surface)] lg:hidden"
							aria-label="Toggle navigation"
						>
							<Menu class="h-[18px] w-[18px]" />
						</button>
						<button
							type="button"
							onclick={toggleDesktopSidebar}
							class="hidden h-9 w-9 cursor-pointer items-center justify-center rounded-[6px] text-[var(--text)] transition-colors duration-150 hover:bg-[var(--surface)] lg:flex"
							aria-label={isSidebarCollapsed ? 'Expand sidebar' : 'Collapse sidebar'}
							title={isSidebarCollapsed ? 'Expand sidebar' : 'Collapse sidebar'}
						>
							<Menu class="h-[18px] w-[18px]" />
						</button>
						<a
							href="/"
							class="flex items-center gap-2 rounded-[6px] px-1 py-1 text-base font-semibold tracking-tight whitespace-nowrap text-[var(--text)]"
						>
							<img src="/favicon.ico" alt="Aurahub" class="h-6 w-6 shrink-0 object-contain" />
							<span class="hidden sm:inline">Aurahub</span>
						</a>
					</div>

					<!-- Search (widest element) -->
					<div class="hidden min-w-0 flex-1 justify-center px-2 md:flex">
						<div class="w-full max-w-[680px]">
							<SearchAutocomplete placeholder="Search videos and channels" />
						</div>
					</div>

					<!-- Right actions -->
					<div class="ml-auto flex shrink-0 items-center gap-1 sm:gap-1.5 md:ml-0">
						<button
							type="button"
							onclick={() => (isMobileSearchOpen = true)}
							class="flex h-9 w-9 cursor-pointer items-center justify-center rounded-[6px] text-[var(--text)] hover:bg-[var(--surface)] md:hidden"
							aria-label="Open search"
						>
							<Search class="h-[18px] w-[18px]" />
						</button>

						{#if userState.isLoaded && userState.user}
							<a
								href="/upload"
								data-sveltekit-preload-data="off"
								class="hidden h-8 items-center gap-1.5 rounded-[6px] border border-[var(--border)] bg-[var(--surface)] px-2.5 text-xs font-medium whitespace-nowrap text-[var(--text)] transition-colors duration-150 hover:bg-[var(--hover)] sm:inline-flex"
							>
								<Plus class="h-3.5 w-3.5" />
								<span>Upload</span>
							</a>
						{/if}

						<button
							type="button"
							onclick={toggleTheme}
							class="flex h-9 w-9 cursor-pointer items-center justify-center rounded-[6px] text-[var(--text)] transition-colors duration-150 hover:bg-[var(--surface)]"
							aria-label={isDark ? 'Switch to light theme' : 'Switch to dark theme'}
							title={isDark ? 'Light theme' : 'Dark theme'}
						>
							{#if isDark}
								<Sun class="h-4 w-4" />
							{:else}
								<Moon class="h-4 w-4" />
							{/if}
						</button>

						{#if userState.isLoaded && userState.user?.showAdultContent}
							<button
								type="button"
								onclick={handleToggleContentMode}
								class="inline-flex h-8 cursor-pointer items-center gap-1 rounded-[6px] border px-1.5 text-xs font-medium whitespace-nowrap transition-colors duration-150 sm:gap-1.5 sm:px-2 {contentModeState.isAdult
									? 'border-[var(--accent)] bg-[var(--bg)] text-[var(--accent)]'
									: 'border-[var(--border)] bg-[var(--surface)] text-[var(--text)] hover:bg-[var(--hover)]'}"
								title={contentModeState.isAdult
									? '18+ mode active — click for safe mode'
									: 'Safe mode — click for 18+ mode'}
								aria-label="Toggle content mode"
							>
								<ShieldCheck class="h-3.5 w-3.5 shrink-0" />
								<span class="tabular-nums {contentModeState.isAdult ? '' : 'hidden sm:inline'}">
									{contentModeState.isAdult ? '18+' : 'Safe'}
								</span>
							</button>
						{/if}

						{#if userState.isLoaded}
							{#if userState.user}
								<NotificationBell />
								<a
									href="/profile/{userState.user.username}"
									class="flex h-9 w-9 items-center justify-center rounded-[6px] transition-colors duration-150 hover:bg-[var(--surface)]"
									title="@{userState.user.username}"
									aria-label="Your channel"
								>
									<img
										src={resolveAvatar(userState.user.avatar, userState.user.username)}
										alt={userState.user.username}
										class="h-7 w-7 rounded-full border border-[var(--border)] object-cover"
									/>
								</a>
								<button
									type="button"
									onclick={handleLogout}
									class="hidden h-9 w-9 cursor-pointer items-center justify-center rounded-[6px] text-[var(--text-2)] transition-colors duration-150 hover:bg-[var(--surface)] hover:text-[var(--text)] sm:flex"
									aria-label="Log out"
									title="Log out"
								>
									<LogOut class="h-4 w-4" />
								</button>
							{:else}
								<a
									href="/login"
									class="hidden h-8 items-center rounded-[6px] border border-[var(--border)] bg-[var(--bg)] px-3 text-xs font-medium whitespace-nowrap text-[var(--text)] transition-colors duration-150 hover:bg-[var(--surface)] sm:inline-flex"
								>
									Sign in
								</a>
								<a
									href="/signup"
									class="inline-flex h-8 items-center rounded-[6px] bg-[var(--accent)] px-3 text-xs font-medium whitespace-nowrap text-[var(--accent-fg)] transition-colors duration-150 hover:bg-[var(--accent-hover)]"
								>
									Sign up
								</a>
							{/if}
						{/if}
					</div>
				{/if}
			</div>
		</header>

		<div class="relative flex flex-1 min-w-0">
			<!-- Mobile sidebar backdrop -->
			{#if isSidebarOpen}
				<button
					type="button"
					class="fixed inset-0 z-40 h-full w-full cursor-default border-none bg-black/50 lg:hidden"
					aria-label="Close navigation"
					onclick={() => (isSidebarOpen = false)}
				></button>
			{/if}

			<!-- Slim collapsible sidebar -->
			<aside
				class="fixed inset-y-14 left-0 z-40 w-[208px] shrink-0 overflow-y-auto border-r border-[var(--border)] bg-[var(--bg)] pb-16 transition-transform duration-150 md:pb-0 lg:sticky lg:top-14 lg:h-[calc(100dvh-3.5rem)] lg:translate-x-0 {isSidebarOpen
					? 'translate-x-0'
					: '-translate-x-full'} {isSidebarCollapsed ? 'lg:w-14' : 'lg:w-[208px]'}"
			>
				<nav
					aria-label="Primary navigation"
					class="flex flex-col gap-1 p-2 {isSidebarCollapsed ? 'lg:items-center lg:px-1' : ''}"
				>
					<a href="/" onclick={() => (isSidebarOpen = false)} class={navLinkClass('/')} title="Home" aria-current={isActive('/') ? 'page' : undefined}>
						<Home class={iconClass('/')} />
						<span class={isSidebarCollapsed ? 'lg:hidden' : ''}>Home</span>
					</a>
					<a href="/shorts" data-sveltekit-preload-data="off" onclick={() => (isSidebarOpen = false)} class={navLinkClass('/shorts')} title="Shorts" aria-current={isActive('/shorts') ? 'page' : undefined}>
						<Smartphone class={iconClass('/shorts')} />
						<span class={isSidebarCollapsed ? 'lg:hidden' : ''}>Shorts</span>
					</a>

					{#if userState.isLoaded && userState.user}
						<a href="/subscriptions" onclick={() => (isSidebarOpen = false)} class={navLinkClass('/subscriptions')} title="Subscriptions" aria-current={isActive('/subscriptions') ? 'page' : undefined}>
							<PlaySquare class={iconClass('/subscriptions')} />
							<span class={isSidebarCollapsed ? 'lg:hidden' : ''}>Subscriptions</span>
						</a>

						<div class="my-2 h-px w-full bg-[var(--border)]"></div>
						<div class="px-2.5 pt-1 pb-0.5 text-xs font-medium text-[var(--text-2)] {isSidebarCollapsed ? 'lg:hidden' : ''}">Library</div>

						<a href="/notifications" onclick={() => (isSidebarOpen = false)} class={navLinkClass('/notifications')} title="Notifications" aria-current={isActive('/notifications') ? 'page' : undefined}>
							<Bell class={iconClass('/notifications')} />
							<span class={isSidebarCollapsed ? 'lg:hidden' : ''}>Notifications</span>
						</a>
						<a href="/history" onclick={() => (isSidebarOpen = false)} class={navLinkClass('/history')} title="History" aria-current={isActive('/history') ? 'page' : undefined}>
							<Clock class={iconClass('/history')} />
							<span class={isSidebarCollapsed ? 'lg:hidden' : ''}>History</span>
						</a>
						<a href="/watch-later" onclick={() => (isSidebarOpen = false)} class={navLinkClass('/watch-later')} title="Watch later" aria-current={isActive('/watch-later') ? 'page' : undefined}>
							<Bookmark class={iconClass('/watch-later')} />
							<span class={isSidebarCollapsed ? 'lg:hidden' : ''}>Watch later</span>
						</a>
						<a href="/my-playlists" onclick={() => (isSidebarOpen = false)} class={navLinkClass('/my-playlists')} title="Playlists" aria-current={isActive('/my-playlists') || isActive('/playlist') ? 'page' : undefined}>
							<ListVideo class={iconClass('/my-playlists')} />
							<span class={isSidebarCollapsed ? 'lg:hidden' : ''}>Playlists</span>
						</a>

						<div class="my-2 h-px w-full bg-[var(--border)]"></div>
						<div class="px-2.5 pt-1 pb-0.5 text-xs font-medium text-[var(--text-2)] {isSidebarCollapsed ? 'lg:hidden' : ''}">Creator</div>

						<a href="/dashboard" data-sveltekit-preload-data="off" onclick={() => (isSidebarOpen = false)} class={navLinkClass('/dashboard')} title="Dashboard" aria-current={isActive('/dashboard') ? 'page' : undefined}>
							<Video class={iconClass('/dashboard')} />
							<span class={isSidebarCollapsed ? 'lg:hidden' : ''}>Dashboard</span>
						</a>
						<a href="/analytics" data-sveltekit-preload-data="off" onclick={() => (isSidebarOpen = false)} class={navLinkClass('/analytics')} title="Analytics" aria-current={isActive('/analytics') ? 'page' : undefined}>
							<BarChart2 class={iconClass('/analytics')} />
							<span class={isSidebarCollapsed ? 'lg:hidden' : ''}>Analytics</span>
						</a>
						<a href="/profile" onclick={() => (isSidebarOpen = false)} class={navLinkClass('/profile')} title="Settings" aria-current={currentPath === '/profile' ? 'page' : undefined}>
							<Settings class={currentPath === '/profile' ? 'h-[18px] w-[18px] shrink-0 text-[var(--accent)]' : 'h-[18px] w-[18px] shrink-0 text-[var(--text-2)]'} />
							<span class={isSidebarCollapsed ? 'lg:hidden' : ''}>Settings</span>
						</a>
					{/if}

					{#if userState.isLoaded && userState.user?.isAdmin}
						<div class="my-2 h-px w-full bg-[var(--border)]"></div>
						<a href="/admin" data-sveltekit-preload-data="off" onclick={() => (isSidebarOpen = false)} class={navLinkClass('/admin')} title="Admin" aria-current={isActive('/admin') ? 'page' : undefined}>
							<Shield class={iconClass('/admin')} />
							<span class={isSidebarCollapsed ? 'lg:hidden' : ''}>Admin</span>
						</a>
					{/if}
				</nav>
			</aside>

			<!-- Main content -->
			<main class="min-w-0 flex-1">
				<div class="mx-auto w-full max-w-[1440px] px-4 py-4 sm:px-6 sm:py-5">
					{@render children()}
				</div>
			</main>
		</div>

		<!-- Mobile bottom tabs -->
		<nav
			aria-label="Mobile navigation"
			class="fixed right-0 bottom-0 left-0 z-50 flex h-14 items-center justify-around border-t border-[var(--border)] bg-[var(--bg)] px-1 text-xs md:hidden"
		>
			<a href="/" class="flex flex-col items-center gap-0.5 px-2 py-1 {isActive('/') ? 'font-medium text-[var(--accent)]' : 'text-[var(--text-2)]'}">
				<Home class="h-[18px] w-[18px]" />
				<span>Home</span>
			</a>
			<a href="/shorts" data-sveltekit-preload-data="off" class="flex flex-col items-center gap-0.5 px-2 py-1 {isActive('/shorts') ? 'font-medium text-[var(--accent)]' : 'text-[var(--text-2)]'}">
				<Smartphone class="h-[18px] w-[18px]" />
				<span>Shorts</span>
			</a>
			{#if userState.isLoaded && userState.user}
				<a href="/upload" data-sveltekit-preload-data="off" class="flex flex-col items-center gap-0.5 px-2 py-1 {isActive('/upload') ? 'font-medium text-[var(--accent)]' : 'text-[var(--text-2)]'}">
					<Plus class="h-[18px] w-[18px]" />
					<span>Upload</span>
				</a>
				<a href="/subscriptions" class="flex flex-col items-center gap-0.5 px-2 py-1 {isActive('/subscriptions') ? 'font-medium text-[var(--accent)]' : 'text-[var(--text-2)]'}">
					<PlaySquare class="h-[18px] w-[18px]" />
					<span>Subs</span>
				</a>
			{/if}
			{#if userState.isLoaded && userState.user}
				<a href="/profile/{userState.user.username}" class="flex flex-col items-center gap-0.5 px-2 py-1 {isActive(`/profile/${userState.user.username}`) ? 'font-medium text-[var(--accent)]' : 'text-[var(--text-2)]'}">
					<img
						src={resolveAvatar(userState.user.avatar, userState.user.username)}
						alt={userState.user.username}
						class="h-[18px] w-[18px] rounded-full object-cover"
					/>
					<span>You</span>
				</a>
			{:else}
				<a href="/login" class="flex flex-col items-center gap-0.5 px-2 py-1 {isActive('/login') ? 'font-medium text-[var(--accent)]' : 'text-[var(--text-2)]'}">
					<User class="h-[18px] w-[18px]" />
					<span>Sign in</span>
				</a>
			{/if}
		</nav>
	</div>

	<MiniPlayerHost />
	<AdultConsentModal
		bind:isOpen={() => isConsentModalOpen, (open) => { if (!open) closeConsentModal(); }}
		onConsent={onConsentConfirmed}
	/>
</QueryClientProvider>
