<script lang="ts">
    import { onDestroy } from "svelte";
    import { _ } from "svelte-i18n";
    import {
        showLoginModal,
        startLogin,
        loginWithEmail,
        registerWithEmail,
        resendVerificationEmail,
        requestPasswordReset,
        connectCustomServerPassword,
        testCustomServerConnection,
        loginModalMode,
        customServerStatus,
    } from "$lib/stores/sync";
    import { isMobile, registerBackHandler } from "$lib/stores/mobile";
    import {
        modalBackdropTransition,
        responsiveModalInTransition,
        responsiveModalOutTransition,
    } from "$lib/motion";
    import { slide } from "svelte/transition";
    import Icon from "$lib/components/Icon.svelte";
    import { sheetDragDismiss } from "$lib/actions/sheetDrag";
    import { portal } from "$lib/actions/portal";

    type FlowStep = "method" | "details";
    type DetailView = "email_signin" | "email_signup" | "forgot" | "verify_pending" | "custom_server";

    let unregisterBackHandler: (() => void) | null = null;
    let wasOpen = false;

    let flowStep: FlowStep = "method";
    let detailView: DetailView = "email_signin";

    let isLoading = false;
    let isTesting = false;

    let serverUrl = "";
    let username = "";
    let password = "";
    let errorText = "";
    let successText = "";

    let cloudEmail = "";
    let cloudPassword = "";
    let cloudConfirmPassword = "";
    let cloudName = "";
    let cloudError = "";
    let cloudSuccess = "";
    let needsVerificationResend = false;
    let resendingVerification = false;

    $: if ($showLoginModal && !wasOpen) {
        wasOpen = true;
        if ($loginModalMode === "custom_server") {
            flowStep = "details";
            detailView = "custom_server";
        } else {
            flowStep = "method";
            detailView = "email_signin";
        }
    } else if (!$showLoginModal && wasOpen) {
        wasOpen = false;
    }

    $: if ($showLoginModal) {
        if (!unregisterBackHandler) {
            unregisterBackHandler = registerBackHandler(() => {
                if (flowStep === "details" && $loginModalMode !== "custom_server") {
                    goToMethodStep();
                    return true;
                }
                close();
                return true;
            });
        }
    } else if (unregisterBackHandler) {
        unregisterBackHandler();
        unregisterBackHandler = null;
    }

    onDestroy(() => {
        if (unregisterBackHandler) {
            unregisterBackHandler();
            unregisterBackHandler = null;
        }
    });

    function close() {
        showLoginModal.set(false);
        loginModalMode.set("oauth");
        flowStep = "method";
        detailView = "email_signin";
        serverUrl = "";
        username = "";
        password = "";
        errorText = "";
        successText = "";
        isTesting = false;
        cloudEmail = "";
        cloudPassword = "";
        cloudConfirmPassword = "";
        cloudName = "";
        cloudError = "";
        cloudSuccess = "";
        needsVerificationResend = false;
        resendingVerification = false;
    }

    function clearMessages() {
        errorText = "";
        successText = "";
        cloudError = "";
        cloudSuccess = "";
        needsVerificationResend = false;
    }

    function goToMethodStep() {
        flowStep = "method";
        clearMessages();
    }

    function openDetailStep(view: DetailView) {
        if (view !== "custom_server" && $customServerStatus.connected) {
            cloudError = $_('auth.disconnectCustomServerFirst', {
                default: 'Disconnect from your custom server before signing in to Audion Cloud.',
            });
            return;
        }
        detailView = view;
        flowStep = "details";
        loginModalMode.set(view === "custom_server" ? "custom_server" : "oauth");
        clearMessages();
        if (view !== "email_signup") {
            cloudConfirmPassword = "";
        }
    }

    function normalizeCommandError(err: unknown): { message: string; unverified: boolean } {
        const raw = err instanceof Error ? err.message : String(err);
        if (raw.startsWith("EMAIL_NOT_VERIFIED::")) {
            return {
                message: raw.slice("EMAIL_NOT_VERIFIED::".length),
                unverified: true,
            };
        }
        return { message: raw, unverified: false };
    }

    async function handleCloudEmailSubmit() {
        if (isLoading || $customServerStatus.connected) return;
        cloudError = "";
        cloudSuccess = "";
        needsVerificationResend = false;

        const email = cloudEmail.trim();
        if (!email) {
            cloudError = $_('auth.emailRequired', { default: 'Please enter your email address' });
            return;
        }

        if (detailView === "forgot") {
            isLoading = true;
            try {
                cloudSuccess = await requestPasswordReset(email);
            } catch (err) {
                cloudError = normalizeCommandError(err).message;
            } finally {
                isLoading = false;
            }
            return;
        }

        if (!cloudPassword) {
            cloudError = $_('auth.emailPasswordRequired', { default: 'Email and password are required' });
            return;
        }

        if (detailView === "email_signup") {
            if (cloudPassword.length < 8) {
                cloudError = $_('auth.passwordTooShort', { default: 'Password must be at least 8 characters' });
                return;
            }
            if (cloudPassword !== cloudConfirmPassword) {
                cloudError = $_('auth.passwordsDoNotMatch', { default: 'Passwords do not match' });
                return;
            }

            isLoading = true;
            try {
                const res = await registerWithEmail(email, cloudPassword, cloudName);
                cloudPassword = "";
                cloudConfirmPassword = "";
                cloudSuccess = res.message;
                detailView = "verify_pending";
            } catch (err) {
                cloudError = normalizeCommandError(err).message;
            } finally {
                isLoading = false;
            }
            return;
        }

        isLoading = true;
        try {
            await loginWithEmail(email, cloudPassword);
            close();
        } catch (err) {
            const parsed = normalizeCommandError(err);
            cloudError = parsed.message;
            needsVerificationResend = parsed.unverified;
        } finally {
            isLoading = false;
        }
    }

    async function handleResendVerification() {
        const email = cloudEmail.trim();
        if (!email || resendingVerification) return;
        resendingVerification = true;
        cloudError = "";
        try {
            cloudSuccess = await resendVerificationEmail(email);
            needsVerificationResend = false;
        } catch (err) {
            cloudError = normalizeCommandError(err).message;
        } finally {
            resendingVerification = false;
        }
    }

    async function loginWith(provider: "google" | "github") {
        if ($customServerStatus.connected) {
            cloudError = $_('auth.disconnectCustomServerFirst', {
                default: 'Disconnect from your custom server before signing in to Audion Cloud.',
            });
            return;
        }
        isLoading = true;
        cloudError = "";
        try {
            await startLogin(provider);
        } catch (err) {
            console.error("[Login] Failed:", err);
            cloudError = normalizeCommandError(err).message;
        } finally {
            isLoading = false;
        }
    }

    async function handleTestConnection() {
        if (!serverUrl) {
            errorText = $_('auth.serverUrlRequired');
            return;
        }
        if (!username || !password) {
            errorText = $_('auth.usernamePasswordRequired');
            return;
        }

        isTesting = true;
        errorText = "";
        successText = "";
        try {
            await testCustomServerConnection(serverUrl, username, password);
            successText = $_('auth.connectionTestSuccess');
        } catch (err) {
            console.error("[Custom Server Test Connection] Failed:", err);
            errorText = String(err);
        } finally {
            isTesting = false;
        }
    }

    async function handleCustomConnect() {
        if (!serverUrl) {
            errorText = $_('auth.serverUrlRequired');
            return;
        }
        if (!username || !password) {
            errorText = $_('auth.usernamePasswordRequired');
            return;
        }

        isLoading = true;
        errorText = "";
        successText = "";
        try {
            await connectCustomServerPassword(serverUrl, username, password);
            close();
        } catch (err) {
            console.error("[Custom Server Connect] Failed:", err);
            errorText = String(err);
        } finally {
            isLoading = false;
        }
    }

    function handleKeydown(e: KeyboardEvent) {
        if (e.key === "Escape") close();
    }

    function getDetailHeading(view: DetailView): string {
        switch (view) {
            case "email_signup":
                return $_('auth.createAccountBtn', { default: 'Create Account' });
            case "forgot":
                return $_('auth.forgotPasswordTitle', { default: 'Reset Password' });
            case "verify_pending":
                return $_('auth.verifyEmailTitle', { default: 'Check your email' });
            case "custom_server":
                return $_('auth.customServerTitle', { default: 'Self-Hosted Server' });
            default:
                return $_('auth.signInWithEmail', { default: 'Sign in with Email' });
        }
    }
</script>

<svelte:window on:keydown={handleKeydown} />

{#if $showLoginModal}
    <!-- svelte-ignore a11y_click_events_have_key_events -->
    <!-- svelte-ignore a11y_no_static_element_interactions -->
    <div class="overlay" class:mobile-menu-backdrop={$isMobile} use:portal transition:modalBackdropTransition on:click={close}>
        <div
            class="modal"
            class:mobile-menu-sheet={$isMobile}
            use:sheetDragDismiss={{ enabled: $isMobile, onClose: close }}
            in:responsiveModalInTransition
            out:responsiveModalOutTransition
            on:click|stopPropagation
            role="dialog"
            aria-modal="true"
            aria-label={flowStep === "method"
                ? $_('auth.signInTitle', { default: 'Account & Sync' })
                : getDetailHeading(detailView)}
        >
            {#if $isMobile}
                <div class="sheet-handle-zone" aria-hidden="true">
                    <div class="sheet-handle"></div>
                </div>
            {/if}

            <div class="modal-top-bar">
                <div class="modal-header-content">
                    <h2>{$_('auth.signInTitle', { default: 'Account & Sync' })}</h2>
                    <p class="subtitle">
                        {#if flowStep === "method"}
                            {$_('auth.chooseMethodSubtitle', { default: 'Step 1 of 2: Pick how you want to sign in or sync.' })}
                        {:else}
                            {$_('auth.fillInfoSubtitle', { default: 'Step 2 of 2: Enter your account details.' })}
                        {/if}
                    </p>
                </div>
                <button type="button" class="close-btn" on:click={close} aria-label="Close" title="Close (Esc)">
                    <Icon name="x" size={18} />
                </button>
            </div>

            <!-- Two-Step Flow Tabs -->
            <div class="segmented-tabs" class:single={flowStep === "method"} role="tablist" aria-label="Login Steps">
                <button
                    type="button"
                    role="tab"
                    id="step-tab-method"
                    aria-selected={flowStep === "method"}
                    aria-controls="step-panel-method"
                    class="tab-btn {flowStep === 'method' ? 'active' : ''}"
                    on:click={goToMethodStep}
                >
                    <span class="step-num">1</span>
                    <span class="tab-label">{$_('auth.stepMethod', { default: 'Method' })}</span>
                </button>

                {#if flowStep === "details"}
                    <button
                        type="button"
                        role="tab"
                        id="step-tab-details"
                        aria-selected={flowStep === "details"}
                        aria-controls="step-panel-details"
                        class="tab-btn active"
                    >
                        <span class="step-num">2</span>
                        <span class="tab-label">{$_('auth.stepDetails', { default: 'Details' })}</span>
                    </button>
                {/if}
            </div>

            <div class="modal-body">
                {#if flowStep === "method"}
                    <div id="step-panel-method" role="tabpanel" aria-labelledby="step-tab-method" class="tab-panel">
                        <div class="trial-banner-compact">
                            <span class="trial-pill-tag">
                                <Icon name="zap" size={11} />
                                {$_('auth.cloudSyncBadge', { default: '7-Day Free Trial' })}
                            </span>
                            <span class="trial-banner-note">
                                {$_('auth.trialCompactDesc', { default: 'Included with Audion Cloud. No payment needed to start.' })}
                            </span>
                        </div>

                        {#if $customServerStatus.connected}
                            <div class="server-connected-warning" transition:slide={{ duration: 150 }}>
                                <Icon name="alert-triangle" size={15} />
                                <span>{$_('auth.disconnectCustomServerFirst', { default: 'Disconnect from your custom server before signing in to Audion Cloud.' })}</span>
                            </div>
                        {/if}

                        {#if cloudError}
                            <div class="error-text" role="alert" transition:slide={{ duration: 150 }}>
                                {cloudError}
                            </div>
                        {/if}

                        <div class="method-list">
                            <!-- Google -->
                            <button
                                type="button"
                                class="provider-btn"
                                on:click={() => loginWith("google")}
                                disabled={isLoading || $customServerStatus.connected}
                            >
                                <div class="provider-icon" aria-hidden="true">
                                    <svg viewBox="0 0 24 24" width="20" height="20">
                                        <path fill="#4285F4" d="M22.56 12.25c0-.78-.07-1.53-.2-2.25H12v4.26h5.92a5.06 5.06 0 0 1-2.2 3.32v2.77h3.57c2.08-1.92 3.28-4.74 3.28-8.1z" />
                                        <path fill="#34A853" d="M12 23c2.97 0 5.46-.98 7.28-2.66l-3.57-2.77c-.98.66-2.23 1.06-3.71 1.06-2.86 0-5.29-1.93-6.16-4.53H2.18v2.84C3.99 20.53 7.7 23 12 23z" />
                                        <path fill="#FBBC05" d="M5.84 14.09c-.22-.66-.35-1.36-.35-2.09s.13-1.43.35-2.09V7.07H2.18C1.43 8.55 1 10.22 1 12s.43 3.45 1.18 4.93l2.85-2.22.81-.62z" />
                                        <path fill="#EA4335" d="M12 5.38c1.62 0 3.06.56 4.21 1.64l3.15-3.15C17.45 2.09 14.97 1 12 1 7.7 1 3.99 3.47 2.18 7.07l3.66 2.84c.87-2.6 3.3-4.53 6.16-4.53z" />
                                    </svg>
                                </div>
                                <div class="provider-text">
                                    <span class="provider-title">{$_('auth.continueWithGoogle')}</span>
                                    <span class="provider-sub">{$_('auth.audionCloudCaption', { default: 'Official Audion Cloud' })}</span>
                                </div>
                                <span class="provider-chevron" aria-hidden="true">
                                    <Icon name="chevron-right" size={16} />
                                </span>
                            </button>

                            <!-- GitHub -->
                            <button
                                type="button"
                                class="provider-btn"
                                on:click={() => loginWith("github")}
                                disabled={isLoading || $customServerStatus.connected}
                            >
                                <div class="provider-icon" aria-hidden="true">
                                    <svg viewBox="0 0 24 24" width="20" height="20">
                                        <path fill="currentColor" d="M12 1C5.37 1 0 6.37 0 13c0 5.31 3.435 9.795 8.205 11.385.6.105.825-.255.825-.57 0-.285-.015-1.23-.015-2.235-3.015.555-3.795-.735-4.035-1.41-.135-.345-.72-1.41-1.23-1.695-.42-.225-1.02-.78-.015-.795.945-.015 1.62.87 1.845 1.23 1.08 1.815 2.805 1.305 3.495.99.105-.78.42-1.305.765-1.605-2.67-.3-5.46-1.335-5.46-5.925 0-1.305.465-2.385 1.23-3.225-.12-.3-.54-1.53.12-3.18 0 0 1.005-.315 3.3 1.23.96-.27 1.98-.405 3-.405s2.04.135 3 .405c2.295-1.56 3.3-1.23 3.3-1.23.66 1.65.24 2.88.12 3.18.765.84 1.23 1.905 1.23 3.225 0 4.605-2.805 5.625-5.475 5.925.435.375.81 1.095.81 2.22 0 1.605-.015 2.895-.015 3.3 0 .315.225.69.825.57A12.02 12.02 0 0 0 24 13c0-6.63-5.37-12-12-12z" />
                                    </svg>
                                </div>
                                <div class="provider-text">
                                    <span class="provider-title">{$_('auth.continueWithGithub')}</span>
                                    <span class="provider-sub">{$_('auth.audionCloudCaption', { default: 'Official Audion Cloud' })}</span>
                                </div>
                                <span class="provider-chevron" aria-hidden="true">
                                    <Icon name="chevron-right" size={16} />
                                </span>
                            </button>

                            <!-- Email Sign In -->
                            <button
                                type="button"
                                class="provider-btn"
                                on:click={() => openDetailStep("email_signin")}
                                disabled={isLoading || $customServerStatus.connected}
                            >
                                <div class="provider-icon" aria-hidden="true">
                                    <svg viewBox="0 0 24 24" width="20" height="20" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round">
                                        <rect x="2" y="4" width="20" height="16" rx="2" />
                                        <path d="m22 7-8.97 5.7a1.94 1.94 0 0 1-2.06 0L2 7" />
                                    </svg>
                                </div>
                                <div class="provider-text">
                                    <span class="provider-title">{$_('auth.signInWithEmail', { default: 'Sign in with Email' })}</span>
                                    <span class="provider-sub">{$_('auth.emailSignInHint', { default: 'Use your existing email and password' })}</span>
                                </div>
                                <span class="provider-chevron" aria-hidden="true">
                                    <Icon name="chevron-right" size={16} />
                                </span>
                            </button>

                            <!-- Create Account -->
                            <button
                                type="button"
                                class="provider-btn"
                                on:click={() => openDetailStep("email_signup")}
                                disabled={isLoading || $customServerStatus.connected}
                            >
                                <div class="provider-icon" aria-hidden="true">
                                    <Icon name="user" size={20} />
                                </div>
                                <div class="provider-text">
                                    <span class="provider-title">{$_('auth.createAccountBtn', { default: 'Create Account' })}</span>
                                    <span class="provider-sub">{$_('auth.createAccountHint', { default: 'New email account with verification link' })}</span>
                                </div>
                                <span class="provider-chevron" aria-hidden="true">
                                    <Icon name="chevron-right" size={16} />
                                </span>
                            </button>

                            <!-- Self-Hosted Server -->
                            <button
                                type="button"
                                class="provider-btn"
                                on:click={() => openDetailStep("custom_server")}
                                disabled={isLoading}
                            >
                                <div class="provider-icon" aria-hidden="true">
                                    <Icon name="server" size={20} />
                                </div>
                                <div class="provider-text">
                                    <span class="provider-title">{$_('auth.tabCustom', { default: 'Self-Hosted Server' })}</span>
                                    <span class="provider-sub">{$_('auth.customServerHint', { default: 'Connect your own Audion Docker server' })}</span>
                                </div>
                                <span class="provider-chevron" aria-hidden="true">
                                    <Icon name="chevron-right" size={16} />
                                </span>
                            </button>
                        </div>

                        <div class="privacy-guarantee">
                            <Icon name="shield" size={14} className="privacy-icon" />
                            <p class="privacy-note">{$_('auth.privacyNote')}</p>
                        </div>
                    </div>
                {:else}
                    <!-- Step 2: Selected Method Details -->
                    <div id="step-panel-details" role="tabpanel" aria-labelledby="step-tab-details" class="tab-panel">
                        <div class="detail-step-header">
                            <button type="button" class="back-step-btn" on:click={goToMethodStep}>
                                <Icon name="arrow-left" size={14} />
                                <span>{$_('auth.changeMethod', { default: 'Change method' })}</span>
                            </button>
                            <h3 class="detail-step-title">{getDetailHeading(detailView)}</h3>
                        </div>

                        {#if detailView === "custom_server"}
                            <p class="self-hosted-desc">{$_('auth.customServerSubtitle')}</p>

                            <form on:submit|preventDefault={handleCustomConnect} class="custom-server-form">
                                <div class="form-group">
                                    <label for="server-url">{$_('auth.serverUrl')}</label>
                                    <input
                                        id="server-url"
                                        type="url"
                                        placeholder={$_('auth.serverUrlPlaceholder')}
                                        bind:value={serverUrl}
                                        on:input={clearMessages}
                                        disabled={isLoading || isTesting}
                                    />
                                </div>

                                <div class="form-group">
                                    <label for="username">{$_('auth.username')}</label>
                                    <input
                                        id="username"
                                        type="text"
                                        placeholder={$_('auth.username')}
                                        bind:value={username}
                                        on:input={clearMessages}
                                        disabled={isLoading || isTesting}
                                    />
                                </div>

                                <div class="form-group">
                                    <label for="password">{$_('auth.password')}</label>
                                    <input
                                        id="password"
                                        type="password"
                                        placeholder={$_('auth.password')}
                                        bind:value={password}
                                        on:input={clearMessages}
                                        disabled={isLoading || isTesting}
                                    />
                                </div>

                                {#if errorText}
                                    <div class="error-text" role="alert" transition:slide={{ duration: 150 }}>
                                        {errorText}
                                    </div>
                                {/if}

                                {#if successText}
                                    <div class="success-text" role="status" transition:slide={{ duration: 150 }}>
                                        {successText}
                                    </div>
                                {/if}

                                <div class="docker-info-box">
                                    <div class="docker-info-header">
                                        <Icon name="info" size={15} className="docker-info-icon" />
                                        <span>{$_('auth.selfHostingGuide')}</span>
                                    </div>
                                    <p class="docker-info-text">{$_('auth.selfHostingGuideDesc')}</p>
                                    <a href="https://github.com/dupitydumb/audion-server-docker" target="_blank" rel="noreferrer" class="docker-info-link">
                                        github.com/dupitydumb/audion-server-docker
                                        <Icon name="external-link" size={12} />
                                    </a>
                                </div>

                                <div class="form-actions">
                                    <div class="form-actions-row">
                                        <button
                                            type="button"
                                            class="btn-secondary"
                                            on:click={handleTestConnection}
                                            disabled={isLoading || isTesting}
                                        >
                                            {isTesting ? $_('auth.testing') : $_('auth.testConnection')}
                                        </button>
                                        <button
                                            type="submit"
                                            class="btn-primary"
                                            disabled={isLoading || isTesting}
                                        >
                                            {isLoading ? $_('auth.connecting') : $_('auth.connect')}
                                        </button>
                                    </div>
                                </div>
                            </form>
                        {:else if detailView === "verify_pending"}
                            <div class="verify-pending-box" role="status">
                                <p class="verify-pending-desc">
                                    {cloudSuccess || `We sent a verification link to ${cloudEmail}. Open the link in your inbox, then sign in below.`}
                                </p>
                                {#if cloudError}
                                    <div class="error-text" role="alert">{cloudError}</div>
                                {/if}
                                <div class="cloud-auth-actions">
                                    <button
                                        type="button"
                                        class="btn-primary"
                                        on:click={() => openDetailStep("email_signin")}
                                    >
                                        {$_('auth.backToSignIn', { default: 'Back to sign in' })}
                                    </button>
                                    <button
                                        type="button"
                                        class="btn-secondary"
                                        disabled={resendingVerification}
                                        on:click={handleResendVerification}
                                    >
                                        {resendingVerification
                                            ? $_('auth.resendingVerification', { default: 'Sending...' })
                                            : $_('auth.resendVerification', { default: 'Resend verification email' })}
                                    </button>
                                </div>
                            </div>
                        {:else}
                            <form class="cloud-email-form" on:submit|preventDefault={handleCloudEmailSubmit}>
                                {#if detailView === "email_signup"}
                                    <div class="form-group">
                                        <label for="cloud-name">{$_('auth.displayName', { default: 'Name (optional)' })}</label>
                                        <input
                                            id="cloud-name"
                                            type="text"
                                            autocomplete="name"
                                            placeholder={$_('auth.displayNamePlaceholder', { default: 'Your name' })}
                                            bind:value={cloudName}
                                            on:input={clearMessages}
                                            disabled={isLoading || $customServerStatus.connected}
                                        />
                                    </div>
                                {/if}

                                <div class="form-group">
                                    <label for="cloud-email">{$_('auth.email', { default: 'Email' })}</label>
                                    <input
                                        id="cloud-email"
                                        type="email"
                                        autocomplete="email"
                                        placeholder={$_('auth.emailPlaceholder', { default: 'you@example.com' })}
                                        bind:value={cloudEmail}
                                        on:input={clearMessages}
                                        disabled={isLoading || $customServerStatus.connected}
                                    />
                                </div>

                                {#if detailView !== "forgot"}
                                    <div class="form-group">
                                        <label for="cloud-password">{$_('auth.password')}</label>
                                        <input
                                            id="cloud-password"
                                            type="password"
                                            autocomplete={detailView === "email_signup" ? "new-password" : "current-password"}
                                            placeholder={detailView === "email_signup"
                                                ? $_('auth.passwordPlaceholder', { default: 'At least 8 characters' })
                                                : $_('auth.password')}
                                            bind:value={cloudPassword}
                                            on:input={clearMessages}
                                            disabled={isLoading || $customServerStatus.connected}
                                        />
                                    </div>
                                {/if}

                                {#if detailView === "email_signup"}
                                    <div class="form-group">
                                        <label for="cloud-confirm-password">{$_('auth.confirmPassword', { default: 'Confirm Password' })}</label>
                                        <input
                                            id="cloud-confirm-password"
                                            type="password"
                                            autocomplete="new-password"
                                            placeholder={$_('auth.confirmPassword', { default: 'Confirm Password' })}
                                            bind:value={cloudConfirmPassword}
                                            on:input={clearMessages}
                                            disabled={isLoading || $customServerStatus.connected}
                                        />
                                    </div>
                                {/if}

                                {#if cloudError}
                                    <div class="error-text" role="alert" transition:slide={{ duration: 150 }}>
                                        {cloudError}
                                    </div>
                                    {#if needsVerificationResend}
                                        <button
                                            type="button"
                                            class="link-btn"
                                            disabled={resendingVerification}
                                            on:click={handleResendVerification}
                                        >
                                            {resendingVerification
                                                ? $_('auth.resendingVerification', { default: 'Sending...' })
                                                : $_('auth.resendVerification', { default: 'Resend verification email' })}
                                        </button>
                                    {/if}
                                {/if}

                                {#if cloudSuccess}
                                    <div class="success-text" role="status" transition:slide={{ duration: 150 }}>
                                        {cloudSuccess}
                                    </div>
                                {/if}

                                <button
                                    type="submit"
                                    class="btn-primary"
                                    disabled={isLoading || $customServerStatus.connected}
                                >
                                    {#if detailView === "email_signup"}
                                        {isLoading
                                            ? $_('auth.creatingAccount', { default: 'Creating account...' })
                                            : $_('auth.createAccountBtn', { default: 'Create Account' })}
                                    {:else if detailView === "forgot"}
                                        {isLoading
                                            ? $_('auth.sendingResetLink', { default: 'Sending...' })
                                            : $_('auth.sendResetLink', { default: 'Send Reset Link' })}
                                    {:else}
                                        {isLoading
                                            ? $_('auth.signingIn', { default: 'Signing in...' })
                                            : $_('auth.signInBtn', { default: 'Sign In' })}
                                    {/if}
                                </button>

                                <div class="cloud-auth-links">
                                    {#if detailView === "email_signin"}
                                        <button
                                            type="button"
                                            class="link-btn"
                                            on:click={() => openDetailStep("forgot")}
                                        >
                                            {$_('auth.forgotPassword', { default: 'Forgot password?' })}
                                        </button>
                                        <button
                                            type="button"
                                            class="link-btn"
                                            on:click={() => openDetailStep("email_signup")}
                                        >
                                            {$_('auth.needAccount', { default: 'Create an account' })}
                                        </button>
                                    {:else if detailView === "email_signup"}
                                        <button
                                            type="button"
                                            class="link-btn"
                                            on:click={() => openDetailStep("email_signin")}
                                        >
                                            {$_('auth.alreadyHaveAccount', { default: 'Already have an account? Sign in' })}
                                        </button>
                                    {:else}
                                        <button
                                            type="button"
                                            class="link-btn"
                                            on:click={() => openDetailStep("email_signin")}
                                        >
                                            {$_('auth.backToSignIn', { default: 'Back to sign in' })}
                                        </button>
                                    {/if}
                                </div>
                            </form>
                        {/if}
                    </div>
                {/if}
            </div>

            <div class="modal-footer">
                <button type="button" class="btn-text cancel-btn" on:click={close}>{$_('common.cancel')}</button>
            </div>
        </div>
    </div>
{/if}

<style>
    .overlay {
        position: fixed;
        inset: 0;
        padding: calc(16px + var(--safe-area-top, 0px)) 16px calc(16px + var(--safe-area-bottom, 0px));
        background: var(--backdrop-modal);
        display: flex;
        align-items: center;
        justify-content: center;
        z-index: var(--z-modal, 4000);
        backdrop-filter: blur(4px);
    }

    :global(html.platform-android) .overlay {
        backdrop-filter: none;
        -webkit-backdrop-filter: none;
    }

    .modal {
        background: var(--bg-elevated);
        border: 1px solid var(--border-color);
        border-radius: var(--radius-lg);
        width: 100%;
        max-width: 440px;
        max-height: 90dvh;
        box-shadow: var(--shadow-lg);
        overflow: hidden;
        display: flex;
        flex-direction: column;
    }

    .modal-top-bar {
        display: flex;
        align-items: flex-start;
        justify-content: space-between;
        padding: var(--spacing-lg) var(--spacing-lg) var(--spacing-md);
        gap: var(--spacing-md);
    }

    .modal-header-content h2 {
        font-size: 1.25rem;
        font-weight: var(--font-weight-bold);
        color: var(--text-primary);
        margin: 0 0 4px 0;
    }

    .subtitle {
        color: var(--text-secondary);
        font-size: var(--font-size-sm);
        line-height: var(--line-height-normal);
        margin: 0;
    }

    .close-btn {
        background: none;
        border: none;
        color: var(--text-subdued);
        cursor: pointer;
        padding: 4px;
        border-radius: var(--radius-sm);
        display: flex;
        align-items: center;
        justify-content: center;
        transition: color var(--transition-fast), background var(--transition-fast);
        flex-shrink: 0;
    }

    .close-btn:hover {
        color: var(--text-primary);
        background: var(--bg-highlight);
    }

    .close-btn:focus-visible {
        outline: 2px solid var(--accent-primary);
    }

    /* Two-Step Navigation Tabs */
    .segmented-tabs {
        display: grid;
        grid-template-columns: 1fr 1fr;
        gap: 4px;
        padding: 4px;
        background: var(--bg-surface);
        border: 1px solid var(--border-color);
        border-radius: var(--radius-md);
        margin: 0 var(--spacing-lg) var(--spacing-md);
    }

    .segmented-tabs.single {
        grid-template-columns: 1fr;
    }

    .tab-btn {
        display: flex;
        align-items: center;
        justify-content: center;
        gap: 8px;
        padding: 8px 12px;
        border: none;
        border-radius: var(--radius-sm);
        background: transparent;
        color: var(--text-secondary);
        font-size: var(--font-size-sm);
        font-weight: var(--font-weight-medium);
        cursor: pointer;
        transition: background-color var(--transition-fast), border-color var(--transition-fast), color var(--transition-fast), opacity var(--transition-fast), transform var(--transition-fast);
    }

    .tab-btn:hover:not(.active) {
        color: var(--text-primary);
        background: rgba(255, 255, 255, 0.04);
    }

    .tab-btn.active {
        background: var(--bg-elevated);
        color: var(--text-primary);
        font-weight: var(--font-weight-semibold);
        box-shadow: 0 1px 3px rgba(0, 0, 0, 0.3);
    }

    .tab-btn:focus-visible {
        outline: 2px solid var(--accent-primary);
    }

    .step-num {
        display: inline-flex;
        align-items: center;
        justify-content: center;
        width: 18px;
        height: 18px;
        border-radius: var(--radius-full);
        font-size: 0.6875rem;
        font-weight: var(--font-weight-bold);
        background: rgba(255, 255, 255, 0.08);
        color: var(--text-secondary);
    }

    .tab-btn.active .step-num {
        background: color-mix(in srgb, var(--accent-primary) 22%, transparent);
        color: var(--accent-primary);
    }

    .modal-body {
        padding: 0 var(--spacing-lg);
        display: flex;
        flex-direction: column;
        flex: 1;
        min-height: 0;
        overflow-y: auto;
        overscroll-behavior: contain;
    }

    .tab-panel {
        display: flex;
        flex-direction: column;
        gap: var(--spacing-sm);
    }

    .trial-banner-compact {
        display: flex;
        align-items: center;
        gap: 10px;
        flex-wrap: wrap;
        padding: 9px 12px;
        border-radius: var(--radius-md);
        background: color-mix(in srgb, var(--accent-primary) 7%, var(--bg-surface));
        border: 1px solid color-mix(in srgb, var(--accent-primary) 28%, var(--border-color));
    }

    .trial-pill-tag {
        display: inline-flex;
        align-items: center;
        gap: 4px;
        font-size: 0.6875rem;
        font-weight: var(--font-weight-bold);
        text-transform: uppercase;
        letter-spacing: 0.04em;
        color: var(--accent-primary);
        background: color-mix(in srgb, var(--accent-primary) 16%, transparent);
        padding: 2px 8px;
        border-radius: var(--radius-full);
        flex-shrink: 0;
    }

    .trial-banner-note {
        font-size: var(--font-size-xs);
        color: var(--text-secondary);
        line-height: 1.35;
    }

    .server-connected-warning {
        display: flex;
        align-items: center;
        gap: 8px;
        padding: 10px 12px;
        background: rgba(234, 179, 8, 0.1);
        border: 1px solid rgba(234, 179, 8, 0.25);
        border-radius: var(--radius-md);
        color: #facc15;
        font-size: var(--font-size-xs);
        line-height: 1.4;
    }

    .method-list {
        display: flex;
        flex-direction: column;
        gap: 8px;
    }

    .provider-btn {
        display: flex;
        align-items: center;
        gap: 12px;
        padding: 11px 14px;
        border: 1px solid var(--border-color);
        border-radius: var(--radius-md);
        background: var(--bg-surface);
        color: var(--text-primary);
        cursor: pointer;
        width: 100%;
        text-align: left;
        transition: background var(--transition-fast), border-color var(--transition-fast), transform var(--transition-fast);
    }

    .provider-btn:hover:not(:disabled) {
        background: var(--bg-highlight);
        border-color: var(--text-subdued);
        transform: translateY(-1px);
    }

    .provider-btn:focus-visible {
        outline: 2px solid var(--accent-primary);
    }

    .provider-btn:disabled {
        opacity: 0.5;
        cursor: not-allowed;
    }

    .provider-icon {
        display: flex;
        align-items: center;
        justify-content: center;
        width: 24px;
        flex-shrink: 0;
        color: var(--text-primary);
    }

    .provider-text {
        display: flex;
        flex-direction: column;
        gap: 1px;
        flex: 1;
        min-width: 0;
    }

    .provider-title {
        font-size: 0.875rem;
        font-weight: var(--font-weight-semibold);
        color: var(--text-primary);
    }

    .provider-sub {
        font-size: 0.725rem;
        color: var(--text-subdued);
    }

    .provider-chevron {
        color: var(--text-subdued);
        display: inline-flex;
        align-items: center;
        flex-shrink: 0;
    }

    .detail-step-header {
        display: flex;
        align-items: center;
        justify-content: space-between;
        gap: 10px;
        flex-wrap: wrap;
        padding-bottom: 6px;
        border-bottom: 1px solid color-mix(in srgb, var(--border-color), transparent 40%);
    }

    .back-step-btn {
        display: inline-flex;
        align-items: center;
        gap: 6px;
        background: none;
        border: none;
        padding: 4px 6px;
        border-radius: var(--radius-sm);
        color: var(--text-secondary);
        font-size: var(--font-size-xs);
        font-weight: var(--font-weight-medium);
        cursor: pointer;
    }

    .back-step-btn:hover {
        color: var(--text-primary);
        background: var(--bg-highlight);
    }

    .back-step-btn:focus-visible {
        outline: 2px solid var(--accent-primary);
    }

    .detail-step-title {
        font-size: 0.9375rem;
        font-weight: var(--font-weight-bold);
        color: var(--text-primary);
        margin: 0;
    }

    .cloud-email-form,
    .custom-server-form {
        display: flex;
        flex-direction: column;
        gap: var(--spacing-sm);
    }

    .cloud-auth-links {
        display: flex;
        align-items: center;
        justify-content: space-between;
        gap: 8px;
        flex-wrap: wrap;
        margin-top: 2px;
    }

    .link-btn {
        background: none;
        border: none;
        padding: 4px 2px;
        color: var(--accent-primary);
        font-size: var(--font-size-xs);
        font-weight: var(--font-weight-medium);
        cursor: pointer;
        text-align: left;
    }

    .link-btn:hover:not(:disabled) {
        text-decoration: underline;
    }

    .link-btn:focus-visible {
        outline: 2px solid var(--accent-primary);
        outline-offset: 2px;
        border-radius: var(--radius-xs);
    }

    .link-btn:disabled {
        opacity: 0.6;
        cursor: not-allowed;
    }

    .verify-pending-box {
        background: var(--bg-surface);
        border: 1px solid var(--border-color);
        border-radius: var(--radius-md);
        padding: 14px;
        display: flex;
        flex-direction: column;
        gap: 10px;
    }

    .verify-pending-desc {
        font-size: var(--font-size-xs);
        color: var(--text-secondary);
        line-height: 1.45;
        margin: 0;
    }

    .cloud-auth-actions {
        display: flex;
        flex-direction: column;
        gap: 8px;
    }

    .privacy-guarantee {
        display: flex;
        align-items: flex-start;
        gap: 8px;
        padding: 8px 12px;
        border-radius: var(--radius-md);
        background: rgba(255, 255, 255, 0.02);
        border: 1px solid color-mix(in srgb, var(--border-color), transparent 50%);
    }

    :global(.privacy-icon) {
        color: var(--text-subdued);
        flex-shrink: 0;
        margin-top: 2px;
    }

    .privacy-note {
        font-size: var(--font-size-xs);
        color: var(--text-subdued);
        line-height: 1.4;
        margin: 0;
    }

    .self-hosted-desc {
        font-size: var(--font-size-xs);
        color: var(--text-secondary);
        margin: 0;
    }

    .form-group {
        display: flex;
        flex-direction: column;
        gap: 4px;
    }

    .form-group label {
        font-size: var(--font-size-xs);
        font-weight: var(--font-weight-semibold);
        color: var(--text-secondary);
    }

    .form-group input {
        padding: 10px 12px;
        background: var(--bg-surface);
        border: 1px solid var(--border-color);
        border-radius: var(--radius-md);
        color: var(--text-primary);
        font-size: 0.875rem;
        outline: none;
        transition: border-color var(--transition-fast), box-shadow var(--transition-fast);
    }

    .form-group input:focus {
        border-color: var(--accent-primary);
        box-shadow: 0 0 0 2px color-mix(in srgb, var(--accent-primary), transparent 85%);
    }

    .error-text {
        font-size: var(--font-size-xs);
        color: var(--error-color, #ff5c5c);
        line-height: 1.4;
    }

    .success-text {
        font-size: var(--font-size-xs);
        color: #4ade80;
        line-height: 1.4;
    }

    .docker-info-box {
        padding: 10px 12px;
        background: rgba(255, 255, 255, 0.02);
        border: 1px dashed var(--border-color);
        border-radius: var(--radius-md);
        font-size: var(--font-size-xs);
    }

    .docker-info-header {
        display: flex;
        align-items: center;
        gap: 6px;
        font-weight: var(--font-weight-semibold);
        color: var(--text-primary);
        margin-bottom: 4px;
    }

    :global(.docker-info-icon) {
        color: var(--accent-primary);
    }

    .docker-info-text {
        color: var(--text-secondary);
        margin: 0 0 4px 0;
        line-height: 1.35;
    }

    .docker-info-link {
        color: var(--accent-primary);
        text-decoration: underline;
        font-weight: var(--font-weight-medium);
        display: inline-flex;
        align-items: center;
        gap: 4px;
    }

    .docker-info-link:hover {
        opacity: 0.85;
    }

    .form-actions {
        display: flex;
        flex-direction: column;
        gap: var(--spacing-sm);
        margin-top: 4px;
    }

    .form-actions-row {
        display: grid;
        grid-template-columns: 1fr 1fr;
        gap: var(--spacing-sm);
        width: 100%;
    }

    .btn-secondary {
        background: rgba(255, 255, 255, 0.05);
        color: var(--text-primary);
        border: 1px solid var(--border-color);
        padding: 10px;
        border-radius: var(--radius-md);
        font-size: 0.875rem;
        font-weight: var(--font-weight-semibold);
        cursor: pointer;
        transition: background var(--transition-fast), border-color var(--transition-fast), transform var(--transition-fast);
        width: 100%;
        display: flex;
        align-items: center;
        justify-content: center;
    }

    .btn-secondary:hover:not(:disabled) {
        background: rgba(255, 255, 255, 0.1);
        border-color: var(--text-secondary);
        transform: translateY(-1px);
    }

    .btn-secondary:focus-visible {
        outline: 2px solid var(--accent-primary);
    }

    .btn-secondary:disabled {
        opacity: 0.6;
        cursor: not-allowed;
    }

    .btn-primary {
        background: var(--accent-primary);
        color: var(--text-on-accent, #000);
        border: none;
        padding: 10px;
        border-radius: var(--radius-md);
        font-size: 0.875rem;
        font-weight: var(--font-weight-bold);
        cursor: pointer;
        transition: opacity var(--transition-fast), transform var(--transition-fast);
        width: 100%;
        display: flex;
        align-items: center;
        justify-content: center;
    }

    .btn-primary:hover:not(:disabled) {
        opacity: 0.95;
        transform: translateY(-1px);
    }

    .btn-primary:focus-visible {
        outline: 2px solid var(--accent-primary);
        outline-offset: 2px;
    }

    .btn-primary:disabled {
        opacity: 0.6;
        cursor: not-allowed;
    }

    .modal-footer {
        padding: var(--spacing-sm) var(--spacing-lg) var(--spacing-md);
        display: flex;
        justify-content: flex-end;
    }

    .cancel-btn {
        background: none;
        border: none;
        color: var(--text-subdued);
        font-size: var(--font-size-sm);
        cursor: pointer;
        padding: 6px 12px;
        border-radius: var(--radius-sm);
        transition: color var(--transition-fast);
    }

    .cancel-btn:hover {
        color: var(--text-primary);
    }

    .cancel-btn:focus-visible {
        outline: 2px solid var(--accent-primary);
    }

    :global(html.layout-mobile) .modal.mobile-menu-sheet {
        padding-bottom: 0;
    }

    :global(html.layout-mobile) .modal-top-bar {
        padding: 4px var(--spacing-md) var(--spacing-sm);
    }

    :global(html.layout-mobile) .segmented-tabs {
        margin: 0 var(--spacing-md) var(--spacing-sm);
    }

    :global(html.layout-mobile) .modal-body {
        padding: 0 var(--spacing-md);
    }

    :global(html.layout-mobile) .form-actions-row {
        grid-template-columns: repeat(2, minmax(0, 1fr));
    }

    :global(html.layout-mobile) .modal-footer {
        padding: var(--spacing-sm) var(--spacing-md) calc(var(--spacing-md) + var(--safe-area-bottom, 0px));
    }

    :global(html.layout-mobile) .close-btn {
        width: 44px;
        height: 44px;
        min-width: 44px;
        min-height: 44px;
    }

    :global(html.layout-mobile) .tab-btn,
    :global(html.layout-mobile) .provider-btn,
    :global(html.layout-mobile) .back-step-btn,
    :global(html.layout-mobile) .btn-primary,
    :global(html.layout-mobile) .btn-secondary,
    :global(html.layout-mobile) .cancel-btn,
    :global(html.layout-mobile) .link-btn,
    :global(html.layout-mobile) .form-group input {
        min-height: 44px;
    }
</style>
