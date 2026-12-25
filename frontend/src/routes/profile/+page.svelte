<script lang="ts">
	import { onMount } from 'svelte';
	import { getResident } from '#lib/resident.svelte';
	import { fetchApi } from '#lib/postbox';
	import { resolveAvatar } from '#lib/avatar';
	import { Image as ImageIcon, Shield, User, CheckCircle2, XCircle, Loader2 } from 'lucide-svelte';
	import { Button } from '#lib/components/ui/button';
	import { Input } from '#lib/components/ui/input';
	import { Textarea } from '#lib/components/ui/textarea';
	import { Label } from '#lib/components/ui/label';
	import { createMutation, useQueryClient } from '@tanstack/svelte-query';
	import { getContentMode } from '#lib/gatekeeper.svelte';

	const userState = getResident();
	const contentModeState = getContentMode();

	const queryClient = useQueryClient();

	let activeTab = $state('profile'); // 'profile' | 'security'

	// Profile State
	let username = $state(userState.user?.username || '');
	let bio = $state(userState.user?.bio || '');
	let avatar = $state(userState.user?.avatar || '');
	let banner = $state(userState.user?.banner || '');
	let showAdultContent = $state(userState.user?.showAdultContent || false);

	// Security State
	let email = $state(userState.user?.email || '');
	let currentPassword = $state('');
	let password = $state('');
	let confirmPassword = $state('');

	let message = $state({ type: '', text: '' });

	$effect(() => {
		if (userState.user) {
			username = userState.user.username;
			bio = userState.user.bio || '';
			avatar = userState.user.avatar || '';
			banner = userState.user.banner || '';
			email = userState.user.email || '';
			showAdultContent = userState.user.showAdultContent || false;
		}
	});

	const imageUploadMutation = createMutation(
		() => ({
			mutationFn: async ({ file, type }: { file: File; type: 'avatar' | 'banner' }) => {
				const formData = new FormData();
				formData.append('image', file);
				formData.append('type', type);

				return await fetchApi('/user/profile/image', {
					method: 'POST',
					body: formData
				});
			},
			onSuccess: (data, { type }) => {
				if (type === 'avatar') {
					avatar = data.url;
					if (userState.user) userState.user.avatar = data.url;
				} else {
					banner = data.url;
					if (userState.user) userState.user.banner = data.url;
				}
				message = {
					type: 'success',
					text: `${type.charAt(0).toUpperCase() + type.slice(1)} updated successfully!`
				};
			},
			onError: (err: any) => {
				message = { type: 'error', text: err.message || 'Failed to upload image.' };
			}
		}),
		() => queryClient
	);

	async function handleImageUpload(e: Event, type: 'avatar' | 'banner') {
		const target = e.target as HTMLInputElement;
		if (target.files && target.files.length > 0) {
			const file = target.files[0];
			message = { type: '', text: '' };
			imageUploadMutation.mutate({ file, type });
		}
	}

	async function handleAdultToggle(e: Event) {
		const target = e.target as HTMLInputElement;
		const enabled = target.checked;
		showAdultContent = enabled;
		try {
			await fetchApi('/user/profile', {
				method: 'PUT',
				body: JSON.stringify({ showAdultContent: enabled })
			});
			if (userState.user) {
				userState.user.showAdultContent = enabled;
			}
			if (enabled) {
				contentModeState.grantAdultConsent();
			} else {
				contentModeState.revokeAdultConsent();
				contentModeState.setMode(false);
			}
			queryClient.invalidateQueries();
			message = {
				type: 'success',
				text: enabled
					? '18+ content mode enabled! The toggle is now available in the header.'
					: '18+ content mode disabled. The site is now in safe mode.'
			};
		} catch (err: any) {
			showAdultContent = !enabled;
			message = { type: 'error', text: err.message || 'Failed to update content preference.' };
		}
	}

	const saveProfileMutation = createMutation(
		() => ({
			mutationFn: async () => {
				return await fetchApi('/user/profile', {
					method: 'PUT',
					body: JSON.stringify({ bio, showAdultContent, avatar, banner })
				});
			},
			onSuccess: (res) => {
				if (userState.user) {
					userState.setUser({ ...userState.user, ...res, bio, showAdultContent, avatar, banner });
				}
				if (showAdultContent) {
					contentModeState.grantAdultConsent();
				} else {
					contentModeState.revokeAdultConsent();
					contentModeState.setMode(false);
				}
				queryClient.invalidateQueries();
				message = { type: 'success', text: 'Profile updated successfully!' };
			},
			onError: (err: any) => {
				message = { type: 'error', text: err.message || 'Failed to update profile.' };
			}
		}),
		() => queryClient
	);

	const saveSecurityMutation = createMutation(
		() => ({
			mutationFn: async () => {
				if (password) {
					if (!currentPassword) {
						throw new Error('Current password is required to set a new password');
					}
					if (password.length < 8) {
						throw new Error('New password must be at least 8 characters');
					}
					if (password !== confirmPassword) {
						throw new Error('Passwords do not match');
					}
				}
				const body: any = { email };
				if (password) {
					body.password = password;
					body.currentPassword = currentPassword;
				}

				return await fetchApi('/user/security', {
					method: 'PUT',
					body: JSON.stringify(body)
				});
			},
			onSuccess: (res) => {
				if (userState.user) {
					userState.setUser({ ...userState.user, ...res, email });
				}
				message = { type: 'success', text: 'Security settings updated successfully!' };
				currentPassword = '';
				password = '';
				confirmPassword = '';
			},
			onError: (err: any) => {
				message = { type: 'error', text: err.message || 'Failed to update security settings.' };
			}
		}),
		() => queryClient
	);

	function saveProfile(e: Event) {
		e.preventDefault();
		message = { type: '', text: '' };
		saveProfileMutation.mutate();
	}

	function saveSecurity(e: Event) {
		e.preventDefault();
		message = { type: '', text: '' };
		saveSecurityMutation.mutate();
	}
</script>

<svelte:head>
	<title>Settings - Aurahub</title>
</svelte:head>

<div class="mx-auto max-w-3xl space-y-5 pb-8">
	<div class="border-b border-[var(--border)] pb-3">
		<h1 class="text-xl font-semibold text-[var(--text)]">Settings</h1>
		<p class="mt-0.5 text-xs text-[var(--text-2)]">
			Channel profile, content preferences, and account security.
		</p>
	</div>

	<div class="flex gap-1 border-b border-[var(--border)] text-sm">
		<button
			type="button"
			class="flex cursor-pointer items-center gap-1.5 border-b-2 px-3 py-2 text-xs font-medium transition-colors duration-150 {activeTab ===
			'profile'
				? 'border-[var(--accent)] font-semibold text-[var(--text)]'
				: 'border-transparent text-[var(--text-2)] hover:text-[var(--text)]'}"
			onclick={() => {
				activeTab = 'profile';
				message = { type: '', text: '' };
			}}
		>
			<User class="h-3.5 w-3.5" />
			<span>Profile</span>
		</button>
		<button
			type="button"
			class="flex cursor-pointer items-center gap-1.5 border-b-2 px-3 py-2 text-xs font-medium transition-colors duration-150 {activeTab ===
			'security'
				? 'border-[var(--accent)] font-semibold text-[var(--text)]'
				: 'border-transparent text-[var(--text-2)] hover:text-[var(--text)]'}"
			onclick={() => {
				activeTab = 'security';
				message = { type: '', text: '' };
			}}
		>
			<Shield class="h-3.5 w-3.5" />
			<span>Security</span>
		</button>
	</div>

	{#if message.text}
		<div
			class="flex items-center gap-2 rounded-[6px] border px-3 py-2 text-xs {message.type === 'success'
				? 'border-[var(--border)] bg-[var(--surface)] text-[var(--text)]'
				: 'border-[var(--danger)]/40 bg-[var(--danger)]/10 text-[var(--danger)]'}"
			role={message.type === 'success' ? 'status' : 'alert'}
		>
			{#if message.type === 'success'}
				<CheckCircle2 class="h-4 w-4 shrink-0 text-[var(--accent)]" />
			{:else}
				<XCircle class="h-4 w-4 shrink-0" />
			{/if}
			<span>{message.text}</span>
		</div>
	{/if}

	{#if activeTab === 'profile'}
		<div class="space-y-6">
			<!-- Banner & Avatar -->
			<div class="overflow-hidden rounded-[6px] border border-[var(--border)] bg-[var(--bg)]">
				<div class="group relative h-32 w-full bg-[var(--surface)] sm:h-44">
					{#if banner}
						<img src={banner} alt="Banner" class="h-full w-full object-cover" />
					{:else}
						<div class="flex h-full w-full items-center justify-center text-[var(--text-2)]">
							<ImageIcon class="h-7 w-7" />
						</div>
					{/if}
					<label
						class="absolute inset-0 flex cursor-pointer items-center justify-center bg-black/50 text-xs font-medium text-[#eceef0] opacity-0 transition-opacity duration-150 group-hover:opacity-100 [@media(hover:none)]:opacity-100 {imageUploadMutation.isPending
							? 'cursor-not-allowed opacity-100'
							: ''}"
					>
						{#if imageUploadMutation.isPending}
							<span class="flex items-center gap-1.5 rounded-[6px] bg-[#121416]/90 px-3 py-1.5">
								<Loader2 class="h-3.5 w-3.5 animate-spin" /> Uploading
							</span>
						{:else}
							<span class="flex items-center gap-1.5 rounded-[6px] bg-[#121416]/90 px-3 py-1.5">
								<ImageIcon class="h-3.5 w-3.5" /> Change banner
							</span>
							<input
								type="file"
								accept="image/*"
								class="hidden"
								onchange={(e) => handleImageUpload(e, 'banner')}
								disabled={imageUploadMutation.isPending}
							/>
						{/if}
					</label>
				</div>

				<div class="flex items-center gap-4 border-t border-[var(--border)] px-4 py-3">
					<div class="group relative shrink-0">
						<img
							src={resolveAvatar(avatar, username)}
							alt={username || 'Profile picture'}
							class="h-14 w-14 rounded-full border border-[var(--border)] object-cover"
						/>
						<label
							class="absolute inset-0 flex cursor-pointer items-center justify-center rounded-full bg-black/55 text-[10px] font-medium text-[#eceef0] opacity-0 transition-opacity duration-150 group-hover:opacity-100 [@media(hover:none)]:opacity-100"
						>
							{#if !imageUploadMutation.isPending}
								<span>Edit</span>
								<input
									type="file"
									accept="image/*"
									class="hidden"
									onchange={(e) => handleImageUpload(e, 'avatar')}
									disabled={imageUploadMutation.isPending}
								/>
							{/if}
						</label>
					</div>
					<div class="min-w-0">
						<p class="truncate text-sm font-semibold text-[var(--text)]">{username}</p>
						<p class="text-xs text-[var(--text-2)]">Click the banner or avatar to replace it.</p>
					</div>
				</div>
			</div>

			<!-- Form -->
			<form onsubmit={saveProfile} class="space-y-4">
				<div class="space-y-1.5">
					<Label class="text-xs font-medium text-[var(--text)]">Username</Label>
					<Input
						type="text"
						bind:value={username}
						disabled
						title="Username cannot be changed"
						class="bg-[var(--surface)] text-[var(--text-2)]"
					/>
				</div>

				<div class="space-y-1.5">
					<Label class="text-xs font-medium text-[var(--text)]">Bio</Label>
					<Textarea
						bind:value={bio}
						rows={4}
						placeholder="Short channel description"
						class="resize-none"
					/>
				</div>

				<div class="border-t border-[var(--border)] pt-4">
					<h2 class="text-sm font-semibold text-[var(--text)]">Content preferences</h2>
					<label class="mt-3 flex cursor-pointer items-start gap-3 rounded-[6px] border border-[var(--border)] bg-[var(--surface)] p-3.5">
						<input
							type="checkbox"
							checked={showAdultContent}
							onchange={handleAdultToggle}
							class="mt-0.5 h-4 w-4 accent-[var(--accent)]"
						/>
						<div class="space-y-0.5">
							<div class="flex items-center gap-2">
								<span class="text-sm font-medium text-[var(--text)]">Enable 18+ content toggle</span>
								{#if showAdultContent}
									<span class="rounded-[6px] border border-[var(--border)] bg-[var(--bg)] px-1.5 py-0.5 text-xs font-medium text-[var(--text-2)]">
										Enabled
									</span>
								{/if}
							</div>
							<p class="text-xs leading-relaxed text-[var(--text-2)]">
								Shows the Safe / 18+ switch in the top bar for switching feed and search filtering.
							</p>
						</div>
					</label>
				</div>

				<div class="flex justify-end pt-2">
					<Button type="submit" disabled={saveProfileMutation.isPending}>
						{#if saveProfileMutation.isPending}
							<Loader2 class="h-4 w-4 animate-spin" />
						{/if}
						Save profile
					</Button>
				</div>
			</form>
		</div>
	{/if}

	{#if activeTab === 'security'}
		<form onsubmit={saveSecurity} class="space-y-4">
			<div class="space-y-1.5">
				<Label class="text-xs font-medium text-[var(--text)]">Email</Label>
				<Input type="email" bind:value={email} required />
			</div>

			<div class="border-t border-[var(--border)] pt-4 space-y-4">
				<h2 class="text-sm font-semibold text-[var(--text)]">Change password</h2>

				<div class="space-y-1.5">
					<Label class="text-xs font-medium text-[var(--text)]">Current password</Label>
					<Input type="password" bind:value={currentPassword} placeholder="Current password" />
				</div>

				<div class="space-y-1.5">
					<Label class="text-xs font-medium text-[var(--text)]">New password (optional)</Label>
					<Input type="password" bind:value={password} placeholder="Leave blank to keep current password" />
				</div>

				{#if password}
					<div class="space-y-1.5">
						<Label class="text-xs font-medium text-[var(--text)]">Confirm new password</Label>
						<Input type="password" bind:value={confirmPassword} required={!!password} />
					</div>
				{/if}
			</div>

			<div class="flex justify-end pt-2">
				<Button type="submit" disabled={saveSecurityMutation.isPending}>
					{#if saveSecurityMutation.isPending}
						<Loader2 class="h-4 w-4 animate-spin" />
					{/if}
					Save security settings
				</Button>
			</div>
		</form>
	{/if}
</div>
