<script lang="ts">
  import { onMount, onDestroy, tick } from "svelte";
  import { fly } from "svelte/transition";
  import { cubicOut } from "svelte/easing";
  import { _ } from "svelte-i18n";
  import Icon from "$lib/components/Icon.svelte";
  import { isLoggedIn } from "$lib/stores/sync";
  import { appSettings } from "$lib/stores/settings";
  import { isMobile, isMobilePlatform, useDesktopTitleBar, registerBackHandler } from "$lib/stores/mobile";
  import { popoverInTransition, popoverOutTransition, applePageIn, applePageOut } from "$lib/motion";
  import { goBack } from "$lib/stores/view";
  import { pendingSettingsTarget, type SettingsDeepLinkTarget } from "$lib/stores/settingsNavigation";
  import "./settings/styles.css";

  // Section components
  import GeneralSection from "./settings/GeneralSection.svelte";
  import AudioSection from "./settings/AudioSection.svelte";
  import EqualizerEditor from "./settings/EqualizerEditor.svelte";
  import PlaybackSection from "./settings/PlaybackSection.svelte";
  import ProvidersSection from "./settings/ProvidersSection.svelte";
  import LyricsSection from "./settings/LyricsSection.svelte";
  import StorageSection from "./settings/StorageSection.svelte";
  import ArtistsSection from "./settings/ArtistsSection.svelte";
  import SubsonicSection from "./settings/SubsonicSection.svelte";
  import AppearanceSection from "./settings/AppearanceSection.svelte";
  import SkinsSection from "./settings/SkinsSection.svelte";
  import AccountSection from "./settings/AccountSection.svelte";
  import SyncSection from "./settings/SyncSection.svelte";
  import ScrobblingSection from "./settings/ScrobblingSection.svelte";
  import PrivacySection from "./settings/PrivacySection.svelte";
  import AboutSection from "./settings/AboutSection.svelte";
  import LogsSection from "./settings/LogsSection.svelte";

  // Navigation & state
  let activeTab = "general";
  type MobileSubpageId =
    | "library-folders"
    | "library-metadata"
    | "library-artists"
    | "library-subsonic"
    | "account-profile"
    | "account-sync"
    | "account-scrobbling"
    | "playback-lyrics"
    | "appearance-theme"
    | "appearance-background"
    | "appearance-typography"
    | "appearance-layout"
    | "appearance-motion";

  let showEqEditor = false;
  let mobileSubpage: MobileSubpageId | null = null;
  let mobileSearchOpen = false;
  let appearanceAdvancedOpen = false;
  let skinsAdvancedOpen = false;
  let storageMetadataOpen = false;

  function resolveMobileSubpage(
    tab: string,
    targetElementId?: string,
    sectionId?: string,
  ): MobileSubpageId | null {
    const t = targetElementId || "";
    const s = sectionId || "";
    if (tab === "library") {
      if (t.includes("subsonic") || s === "subsonic") return "library-subsonic";
      if (t.includes("artist") || s === "artists") return "library-artists";
      if (
        t.includes("metadata") ||
        t.includes("cover") ||
        t.includes("enricher")
      ) {
        storageMetadataOpen = true;
        return "library-metadata";
      }
      return "library-folders";
    }
    if (tab === "account") {
      if (t.includes("lastfm") || t.includes("listenbrainz") || s === "scrobbling") {
        return "account-scrobbling";
      }
      if (t.includes("sync") || s === "sync") return "account-sync";
      return "account-profile";
    }
    if (tab === "playback") {
      if (t.includes("lyrics") || s === "lyrics") return "playback-lyrics";
      return null;
    }
    if (tab === "appearance") {
      if (t.includes("background")) return "appearance-background";
      if (t.includes("typography") || t.includes("font")) return "appearance-typography";
      if (t.includes("surface") || t.includes("fullscreen")) return "appearance-layout";
      if (t.includes("animation") || t.includes("motion")) return "appearance-motion";
      return "appearance-theme";
    }
    return null;
  }

  function getMobileSubpageTitle(sub: MobileSubpageId | null): string {
    switch (sub) {
      case "library-folders":
        return $_("settings.storage", { default: "Music Folders" });
      case "library-metadata":
        return $_("settings.metadataAndCovers", { default: "Tags, Metadata & Cover Art" });
      case "library-artists":
        return $_("settings.artists", { default: "Artist Parsing" });
      case "library-subsonic":
        return $_("settings.subsonic", { default: "Subsonic / Navidrome" });
      case "account-profile":
        return $_("settings.account", { default: "Account & Profile" });
      case "account-sync":
        return $_("settings.sync", { default: "Cloud Sync" });
      case "account-scrobbling":
        return $_("settings.scrobbling", { default: "Scrobbling" });
      case "playback-lyrics":
        return $_("settings.lyrics", { default: "Lyrics" });
      case "appearance-theme":
        return $_("settings.themeAndColors", { default: "Theme & Colors" });
      case "appearance-background":
        return $_("settings.background", { default: "Background & Wallpaper" });
      case "appearance-typography":
        return $_("settings.typography", { default: "Typography & Fonts" });
      case "appearance-layout":
        return $_("settings.layoutAndGlass", { default: "Shape, Glass & Fullscreen" });
      case "appearance-motion":
        return $_("settings.animations", { default: "Animations & Visualizer" });
      default:
        return "";
    }
  }
  let searchQuery = "";
  let activeIdx = 0;
  let searchInputEl: HTMLInputElement | null = null;
  let searchWrapperRef: HTMLDivElement | null = null;

  $: baseTabs = $appSettings.developerMode
    ? TABS
    : TABS.filter((t) => t.id !== "logs");
  $: visibleTabs = baseTabs.map((t) => {
    if ($isMobilePlatform && t.id === "general") {
      return { ...t, subtitle: "Startup page & language" };
    }
    if ($isMobilePlatform && t.id === "sound") {
      return { ...t, subtitle: "Audio output, equalizer & replay gain" };
    }
    return t;
  });

  const TAB_GROUPS: { id: string; label: string; tabIds: string[] }[] = [
    { id: "app-audio", label: "App & Audio", tabIds: ["general", "sound", "playback"] },
    { id: "content", label: "Content & Services", tabIds: ["extensions", "library"] },
    { id: "personalization", label: "Personalization", tabIds: ["appearance", "skins"] },
    { id: "system", label: "Account & System", tabIds: ["account", "privacy", "about", "logs"] },
  ];

  $: groupedTabs = TAB_GROUPS.map((group) => ({
    ...group,
    tabs: group.tabIds
      .map((id) => visibleTabs.find((t) => t.id === id))
      .filter((t): t is (typeof visibleTabs)[number] => Boolean(t)),
  })).filter((g) => g.tabs.length > 0);
  $: if (!$appSettings.developerMode && activeTab === "logs") {
    activeTab = "general";
  }
  $: if (!$appSettings.developerMode && mobileDetailTab === "logs") {
    mobileDetailTab = null;
  }
  $: currentTabInfo = visibleTabs.find((t) => t.id === activeTab);

  // Mobile drill-down state (null = category list, string = active category detail view)
  let mobileDetailTab: string | null = null;
  let lastMobileSettingsDepth = 0;
  let mobileSettingsDir: "forward" | "back" = "forward";

  $: mobileSettingsDepth = showEqEditor ? 2 : mobileSubpage !== null ? 2 : mobileDetailTab !== null ? 1 : 0;
  $: mobileSettingsKey = showEqEditor
    ? "eq"
    : mobileDetailTab === null
      ? "root"
      : `${mobileDetailTab}:${mobileSubpage ?? "index"}`;
  $: if (mobileSettingsDepth !== lastMobileSettingsDepth) {
    mobileSettingsDir = mobileSettingsDepth >= lastMobileSettingsDepth ? "forward" : "back";
    lastMobileSettingsDepth = mobileSettingsDepth;
  }

  function settingsMobileIn(node: Element) {
    return applePageIn(node, { isMobile: true, direction: mobileSettingsDir, kind: "push" });
  }

  function settingsMobileOut(node: Element) {
    return applePageOut(node, { isMobile: true, direction: mobileSettingsDir, kind: "push" });
  }

  function settingsDesktopIn(node: Element) {
    return applePageIn(node, { isMobile: false, direction: "forward", kind: "push" });
  }

  function settingsDesktopOut(node: Element) {
    return applePageOut(node, { isMobile: false, direction: "forward", kind: "push" });
  }
  let unregisterBackHandler: (() => void) | null = null;

  $: isDesktopView = !$isMobile;

  // ---------------------------------------------------------------------
  // Category Definitions (User Mental Model: 8 Categories)
  // ---------------------------------------------------------------------
  const TABS = [
    {
      id: "general",
      icon: "sliders",
      label: "General",
      subtitle: "Startup, language & shortcuts",
    },
    {
      id: "sound",
      icon: "volume-2",
      label: "Sound",
      subtitle: "Audio driver, equalizer & replay gain",
    },
    {
      id: "playback",
      icon: "play",
      label: "Playback",
      subtitle: "Autoplay & lyrics settings",
    },
    {
      id: "extensions",
      icon: "plugin",
      label: "Extensions",
      subtitle: "Stream providers, metadata & lyrics services",
    },
    {
      id: "library",
      icon: "library",
      label: "Library",
      subtitle: "Music folders, covers & Subsonic",
    },
    {
      id: "appearance",
      icon: "palette",
      label: "Appearance",
      subtitle: "Display mode, accent colors, wallpaper & animations",
    },
    {
      id: "skins",
      icon: "sparkles",
      label: "Skins",
      subtitle: "Installed skins, community themes & custom CSS",
    },
    {
      id: "account",
      icon: "user",
      label: "Account",
      subtitle: "Cloud profile, sync & scrobbling",
    },
    {
      id: "privacy",
      icon: "shield",
      label: "Privacy & Data",
      subtitle: "Remote control & database tools",
    },
    {
      id: "about",
      icon: "info",
      label: "About",
      subtitle: "Version info, updates & support",
    },
    {
      id: "logs",
      icon: "file-text",
      label: "Logs",
      subtitle: "Console output, errors & backend diagnostics",
    },
  ];

  // ---------------------------------------------------------------------
  // Search Index Schema
  // ---------------------------------------------------------------------
  type SettingIndexItem = {
    sectionId: string;
    targetElementId?: string;
    tab: string;
    tabLabel: string;
    title: string;
    subtitle?: string;
    keywords: string[];
    isAdvanced?: boolean;
  };

  const SETTINGS_INDEX: SettingIndexItem[] = [
    // General Tab
    {
      sectionId: "startup",
      targetElementId: "setting-startup-page",
      tab: "general",
      tabLabel: "General",
      title: "Startup Page",
      subtitle: "Choose which view appears when Audion opens",
      keywords: [
        "startup",
        "launch",
        "home page",
        "default view",
        "initial page",
        "boot",
        "last visited",
      ],
    },
    {
      sectionId: "startup",
      targetElementId: "setting-autostart",
      tab: "general",
      tabLabel: "General",
      title: "Launch on Startup",
      subtitle: "Automatically start Audion when your computer boots up",
      keywords: [
        "autostart",
        "boot",
        "windows startup",
        "login",
        "launch at login",
        "background",
      ],
    },
    {
      sectionId: "language",
      targetElementId: "setting-language",
      tab: "general",
      tabLabel: "General",
      title: "Language",
      subtitle: "Switch display language (English, Spanish, French, Russian)",
      keywords: [
        "language",
        "locale",
        "translation",
        "english",
        "espanol",
        "francais",
        "russian",
        "idioma",
        "langue",
      ],
    },
    {
      sectionId: "shortcuts",
      targetElementId: "setting-shortcuts",
      tab: "general",
      tabLabel: "General",
      title: "Keyboard Shortcuts",
      subtitle: "View and customize global player hotkeys and keybindings",
      keywords: [
        "shortcuts",
        "hotkeys",
        "keyboard",
        "keybindings",
        "space",
        "play pause",
        "skip",
        "volume up",
        "volume down",
      ],
    },
    {
      sectionId: "general",
      targetElementId: "setting-radio-enabled",
      tab: "general",
      tabLabel: "General",
      title: "Internet Radio",
      subtitle: "Show the Internet Radio directory in navigation to browse and stream live stations",
      keywords: [
        "radio",
        "internet radio",
        "stations",
        "live",
        "stream",
        "broadcast",
      ],
    },

    // Sound Tab
    {
      sectionId: "audio",
      targetElementId: "setting-output-driver",
      tab: "sound",
      tabLabel: "Sound",
      title: "Output Driver (Audio Backend)",
      subtitle: "Select Native, Rodio, or HTML5 playback engine",
      keywords: [
        "output driver",
        "backend",
        "driver",
        "native",
        "html5",
        "rodio",
        "engine",
        "playback driver",
        "sound engine",
      ],
    },
    {
      sectionId: "audio",
      targetElementId: "setting-output-device",
      tab: "sound",
      tabLabel: "Sound",
      title: "Output Audio Device",
      subtitle: "Choose speakers, headphones, or external sound card",
      keywords: [
        "output device",
        "speakers",
        "headphones",
        "soundcard",
        "dac",
        "audio device",
        "bluetooth",
        "airplay",
      ],
    },
    {
      sectionId: "audio",
      targetElementId: "setting-equalizer",
      tab: "sound",
      tabLabel: "Sound",
      title: "Equalizer & EQ Presets",
      subtitle:
        "Audio frequency bands, presets, customizable EQ response curve",
      keywords: [
        "equalizer",
        "eq",
        "bass",
        "treble",
        "bands",
        "preset",
        "frequency",
        "gain",
        "preamp",
        "sound profile",
      ],
    },
    {
      sectionId: "audio",
      targetElementId: "setting-replay-gain",
      tab: "sound",
      tabLabel: "Sound",
      title: "ReplayGain & Safety Limiter",
      subtitle: "Volume normalization and clipping protection across tracks",
      keywords: [
        "replaygain",
        "replay gain",
        "limiter",
        "clipping",
        "loudness",
        "normalize",
        "volume normalization",
        "safety limiter",
      ],
    },
    {
      sectionId: "audio",
      targetElementId: "setting-crossfade",
      tab: "sound",
      tabLabel: "Sound",
      title: "Crossfade",
      subtitle: "Smooth fade between consecutive tracks (0s to 12s)",
      keywords: [
        "crossfade",
        "fade",
        "transition",
        "gapless",
        "fade in",
        "fade out",
        "overlap",
      ],
    },

    // Playback Tab
    {
      sectionId: "playback",
      targetElementId: "setting-autoplay",
      tab: "playback",
      tabLabel: "Playback",
      title: "Autoplay & Queue",
      subtitle: "Keep playing similar tracks when queue finishes",
      keywords: [
        "playback",
        "autoplay",
        "queue",
        "play",
        "infinite play",
        "continuous",
        "next track",
      ],
    },
    {
      sectionId: "playback",
      targetElementId: "setting-smart-shuffle",
      tab: "playback",
      tabLabel: "Playback",
      title: "Smart Shuffle",
      subtitle: "Weight shuffle order using your listening history",
      keywords: [
        "playback",
        "shuffle",
        "smart",
        "random",
        "history",
        "weighted",
      ],
    },
    {
      sectionId: "lyrics",
      targetElementId: "setting-lyrics-autofetch",
      tab: "playback",
      tabLabel: "Playback",
      title: "Auto-Fetch Lyrics",
      subtitle: "Automatically retrieve synced karaoke lyrics when tracks play",
      keywords: [
        "lyrics",
        "synced",
        "karaoke",
        "lrc",
        "fetch lyrics",
        "online lyrics",
        "lrclib",
        "words",
      ],
    },
    {
      sectionId: "lyrics",
      targetElementId: "setting-lyrics-alignment",
      tab: "playback",
      tabLabel: "Playback",
      title: "Dynamic Lyrics Alignment",
      subtitle: "Structure-aware line alignment based on surrounding lyrics",
      keywords: [
        "lyrics alignment",
        "dynamic alignment",
        "centered lyrics",
        "sing along",
      ],
    },
    {
      sectionId: "lyrics",
      targetElementId: "setting-lyrics-priority",
      tab: "playback",
      tabLabel: "Playback",
      title: "Lyrics Source Priority",
      subtitle:
        "Controls the search order (user, embedded, apple, lrclib, genius)",
      keywords: [
        "lyrics priority",
        "lyrics sources",
        "genius",
        "syllable lyrics",
        "lrclib",
        "source order",
      ],
    },
    {
      sectionId: "lyrics",
      targetElementId: "setting-lyrics-delete",
      tab: "playback",
      tabLabel: "Playback",
      title: "Delete Cached Lyrics",
      subtitle:
        "Bulk remove cached lyrics files for a specific provider or all sources",
      keywords: [
        "delete lyrics",
        "clear lyrics cache",
        "remove lyrics",
        "purge lyrics",
      ],
    },

    // Extensions Tab
    {
      sectionId: "stream-providers",
      targetElementId: "setting-providers-stream",
      tab: "extensions",
      tabLabel: "Extensions",
      title: "Audio Stream Providers",
      subtitle:
        "Plugins and servers that resolve audio playback streams",
      keywords: [
        "stream",
        "streaming",
        "provider",
        "audio source",
        "plugin",
        "media server",
        "music source",
        "playback source",
      ],
    },
    {
      sectionId: "metadata-providers",
      targetElementId: "setting-providers-metadata",
      tab: "extensions",
      tabLabel: "Extensions",
      title: "Metadata & Lyrics Providers",
      subtitle: "Providers for artwork, album info, and synced lyrics",
      keywords: [
        "metadata",
        "lyrics",
        "artwork",
        "musicbrainz",
        "catalog",
        "provider",
        "plugin",
      ],
    },

    // Library Tab
    {
      sectionId: "storage",
      targetElementId: "setting-download-location",
      tab: "library",
      tabLabel: "Library",
      title: "Download Location",
      subtitle: "Directory where downloaded tracks and files are saved",
      keywords: [
        "download location",
        "download folder",
        "downloads",
        "path",
        "save directory",
        "location",
        "folder",
      ],
    },
    {
      sectionId: "storage",
      targetElementId: "setting-music-folders",
      tab: "library",
      tabLabel: "Library",
      title: "Music Library Folders",
      subtitle: "Folders scanned for audio files, tags, and albums",
      keywords: [
        "music folder",
        "scan folder",
        "add folder",
        "directory",
        "rescan",
        "library folder",
        "storage",
        "local music",
      ],
    },
    {
      sectionId: "storage",
      targetElementId: "setting-cover-management",
      tab: "library",
      tabLabel: "Library",
      title: "Cover Management & Cache",
      subtitle: "Sync album covers or merge duplicates to free disk space",
      keywords: [
        "cover",
        "cache",
        "covers",
        "merge duplicates",
        "album art",
        "disk space",
        "artwork",
        "auto fetch",
        "online",
        "download covers",
        "fetch covers",
        "clear fetched covers",
        "remove covers",
      ],
    },
    {
      sectionId: "artists",
      targetElementId: "setting-artist-delimiters",
      tab: "library",
      tabLabel: "Library",
      title: "Artist Separation Delimiters",
      subtitle:
        "Split collaboration tracks by delimiters (feat., ft., ;, /, &)",
      keywords: [
        "artist",
        "separator",
        "featuring",
        "ft",
        "delimiters",
        "split",
        "collab",
        "multiple artists",
        "album artist mode",
      ],
    },
    {
      sectionId: "subsonic",
      targetElementId: "setting-subsonic",
      tab: "library",
      tabLabel: "Library",
      title: "Subsonic & Navidrome Server",
      subtitle:
        "Connect your personal self-hosted music server and stream your remote collection",
      keywords: [
        "subsonic",
        "navidrome",
        "server",
        "stream",
        "remote library",
        "url",
        "credentials",
        "self hosted",
        "jellyfin",
        "airsonic",
        "lms",
      ],
    },

    // Appearance Tab
    {
      sectionId: "appearance",
      targetElementId: "setting-layout-mode",
      tab: "appearance",
      tabLabel: "Appearance",
      title: "Layout Mode (Auto / Desktop / Mobile / Hybrid)",
      subtitle: "Switch between responsive desktop, mobile, or hybrid view",
      keywords: [
        "layout mode",
        "desktop layout",
        "mobile layout",
        "hybrid",
        "responsive",
        "ui mode",
        "phone layout",
      ],
    },
    {
      sectionId: "appearance",
      targetElementId: "setting-theme-mode",
      tab: "appearance",
      tabLabel: "Appearance",
      title: "Theme Mode (Dark / Light / System)",
      subtitle: "Switch between dark, light, or auto theme mode",
      keywords: [
        "theme mode",
        "dark mode",
        "light mode",
        "system mode",
        "theme",
        "color scheme",
      ],
    },
    {
      sectionId: "appearance",
      targetElementId: "setting-accent-color",
      tab: "appearance",
      tabLabel: "Appearance",
      title: "Accent Colors & Palette Swatches",
      subtitle: "Pick preset accents or configure custom HEX accent color",
      keywords: [
        "accent",
        "color",
        "custom colors",
        "palette",
        "green",
        "blue",
        "tokens",
        "swatch",
        "hex",
      ],
    },
    {
      sectionId: "appearance",
      targetElementId: "setting-custom-colors",
      tab: "appearance",
      tabLabel: "Appearance",
      title: "Custom Color Tokens & Player Matching",
      subtitle:
        "Detailed colors for backgrounds, cards, sidebar, text, borders",
      keywords: [
        "tokens",
        "custom colors",
        "background color",
        "card color",
        "sidebar color",
        "match player to art",
        "palette tokens",
      ],
    },
    {
      sectionId: "appearance",
      targetElementId: "setting-background",
      tab: "appearance",
      tabLabel: "Appearance",
      title: "Background Effects & Visualizer",
      subtitle:
        "Gradients, canvas visualizer effects, animations, image/video backgrounds",
      keywords: [
        "background",
        "gradient",
        "canvas",
        "effect",
        "overlay",
        "blur",
        "animation",
        "visualizer",
        "page transition",
        "video background",
      ],
    },
    // Skins & Themes Tab
    {
      sectionId: "skins",
      targetElementId: "setting-skins-folder",
      tab: "skins",
      tabLabel: "Skins",
      title: "Open Skins Folder",
      subtitle: "Open the AppData /skins directory in system file explorer",
      keywords: [
        "skins folder",
        "open skins folder",
        "appdata",
        "skins directory",
        "explorer",
        "finder",
        "custom skins",
        "paste skin",
      ],
    },
    {
      sectionId: "skins",
      targetElementId: "setting-installed-skins",
      tab: "skins",
      tabLabel: "Skins",
      title: "Installed Skins & Themes",
      subtitle: "Manage, preview, and apply standalone skins and folder themes",
      keywords: [
        "installed skins",
        "skins",
        "audionskin",
        "schemes",
        "themes",
        "custom skin",
        "refresh skins",
        "delete skin",
      ],
    },
    {
      sectionId: "skins",
      targetElementId: "setting-skin-studio",
      tab: "skins",
      tabLabel: "Skins",
      title: "Skin Studio (Live Skin & CSS Editor)",
      subtitle: "Customize layouts with CSS, edit color schemes, author skins",
      keywords: [
        "skin studio",
        "skin editor",
        "css",
        "user.css",
        "custom css",
        "schemes",
        "skins",
        "spicetify",
        "author skin",
      ],
    },
    {
      sectionId: "skins",
      targetElementId: "setting-community-skins",
      tab: "skins",
      tabLabel: "Skins",
      title: "Community Skin Browser",
      subtitle:
        "Explore community skins: Nord, Catppuccin, Gruvbox, Liquid Glass, etc.",
      keywords: [
        "skin browser",
        "theme browser",
        "community skins",
        "community themes",
        "nord",
        "catppuccin",
        "mocha",
        "gruvbox",
        "matrix",
        "frost",
        "install skin",
      ],
    },
    {
      sectionId: "skins",
      targetElementId: "setting-custom-css",
      tab: "skins",
      tabLabel: "Skins",
      title: "Custom CSS (user.css)",
      subtitle:
        "Quick live CSS stylesheet injection to style any player element",
      keywords: [
        "css",
        "user.css",
        "custom css",
        "styling",
        "stylesheet",
        "inject css",
        "custom styles",
      ],
      isAdvanced: true,
    },
    {
      sectionId: "skins",
      targetElementId: "setting-theme-package",
      tab: "skins",
      tabLabel: "Skins",
      title: "Skin Package Export & Import",
      subtitle: "Save and load .audionskin and .audiotheme files",
      keywords: [
        "audionskin",
        "audiotheme",
        "export skin",
        "import skin",
        "package",
        "share skin",
        "skins",
      ],
      isAdvanced: true,
    },
    {
      sectionId: "skins",
      targetElementId: "setting-custom-js",
      tab: "skins",
      tabLabel: "Skins",
      title: "Custom JavaScript (Scripts)",
      subtitle: "Allow custom JavaScript scripts to execute with your skins",
      keywords: [
        "custom js",
        "custom javascript",
        "scripts",
        "plugins",
        "extensions",
        "scripting",
      ],
      isAdvanced: true,
    },

    // Account Tab
    {
      sectionId: "account",
      targetElementId: "setting-account-profile",
      tab: "account",
      tabLabel: "Account",
      title: "Account Profile & Supporter Status",
      subtitle: "Cloud sign-in, avatar, and supporter status",
      keywords: [
        "account",
        "login",
        "logout",
        "user",
        "profile",
        "supporter",
        "subscription",
        "avatar",
        "trial",
      ],
    },
    {
      sectionId: "account",
      targetElementId: "setting-custom-server",
      tab: "account",
      tabLabel: "Account",
      title: "Custom Server (Supporter Cloud)",
      subtitle: "Connect to a custom server with URL, username, and password",
      keywords: [
        "custom server",
        "server url",
        "supporter",
        "cloud",
        "music locker",
        "username",
        "password",
        "self-hosted",
        "remote library",
      ],
    },
    {
      sectionId: "sync",
      targetElementId: "setting-sync",
      tab: "account",
      tabLabel: "Account",
      title: "Cloud & Database Sync",
      subtitle: "Real-time synchronization across devices and cloud backup",
      keywords: [
        "sync",
        "cloud sync",
        "backup",
        "devices",
        "pending changes",
        "library status",
        "database sync",
      ],
    },
    {
      sectionId: "scrobbling",
      targetElementId: "setting-listenbrainz",
      tab: "account",
      tabLabel: "Account",
      title: "ListenBrainz & Scrobbling",
      subtitle: "Submit listening history to ListenBrainz and track your stats",
      keywords: [
        "listenbrainz",
        "scrobble",
        "token",
        "tracking",
        "history",
        "stats",
        "lastfm",
        "scrobbling",
      ],
    },

    // Privacy & Data Tab
    {
      sectionId: "privacy",
      targetElementId: "setting-offline-mode",
      tab: "privacy",
      tabLabel: "Privacy & Data",
      title: "Offline Mode",
      subtitle:
        "Disable all automatic outbound internet connections across the app",
      keywords: [
        "offline",
        "offline mode",
        "internet",
        "network",
        "privacy",
        "no internet",
        "airplane",
        "telemetry",
        "connections",
      ],
    },
    {
      sectionId: "privacy",
      targetElementId: "setting-remote-control",
      tab: "privacy",
      tabLabel: "Privacy & Data",
      title: "Remote Control API",
      subtitle:
        "Allow external devices on your local network to discover and control Audion",
      keywords: [
        "privacy",
        "remote control",
        "local api",
        "connect device",
        "remote playback",
        "network",
      ],
    },
    {
      sectionId: "privacy",
      targetElementId: "setting-developer-mode",
      tab: "privacy",
      tabLabel: "Privacy & Data",
      title: "Developer Mode & Diagnostics",
      subtitle:
        "Enable inspection tools, developer console logs, and debug menus",
      keywords: [
        "developer mode",
        "debug",
        "devtools",
        "developer tools",
        "logs",
        "inspection",
      ],
    },
    {
      sectionId: "privacy",
      targetElementId: "setting-export-logs",
      tab: "privacy",
      tabLabel: "Privacy & Data",
      title: "Export Diagnostic Logs",
      subtitle:
        "Export application logs to a file for bug troubleshooting and support",
      keywords: [
        "export logs",
        "diagnostic logs",
        "log file",
        "troubleshooting",
        "error log",
        "report bug",
      ],
    },
    {
      sectionId: "privacy",
      targetElementId: "setting-danger-zone",
      tab: "privacy",
      tabLabel: "Privacy & Data",
      title: "Danger Zone & Reset Database",
      subtitle:
        "Wipe database metadata, clear track index, or delete cloud account",
      keywords: [
        "danger zone",
        "reset database",
        "clear cache",
        "database",
        "wipe",
        "delete account",
        "clear data",
        "reset",
      ],
    },

    // About Tab
    {
      sectionId: "about",
      targetElementId: "setting-check-updates",
      tab: "about",
      tabLabel: "About",
      title: "Check for Updates on Startup",
      subtitle: "Enable or disable checking for app and plugin updates at launch",
      keywords: [
        "updates",
        "check updates",
        "startup updates",
        "github",
        "plugin updates",
        "auto update",
        "ota",
        "offline",
      ],
    },
    {
      sectionId: "about",
      targetElementId: "setting-about-app",
      tab: "about",
      tabLabel: "About",
      title: "About Audion & Updates",
      subtitle: "Version info, credits, release notes, and OTA update checks",
      keywords: [
        "about",
        "version",
        "update",
        "changelog",
        "release",
        "credits",
        "license",
        "github",
        "ota update",
      ],
    },
    {
      sectionId: "about",
      targetElementId: "setting-support-audion",
      tab: "about",
      tabLabel: "About",
      title: "Support Audion & Community Links",
      subtitle:
        "Ko-fi, Patreon, Discord server, Resonate playlists, and GitHub",
      keywords: [
        "support",
        "donate",
        "patreon",
        "pro",
        "kofi",
        "ko-fi",
        "discord",
        "resonate",
        "community",
        "github",
        "issues",
      ],
    },
    {
      sectionId: "logs",
      targetElementId: "logs-heading",
      tab: "logs",
      tabLabel: "Logs",
      title: "Developer Logs",
      subtitle: "Console output, errors & backend diagnostics",
      keywords: [
        "logs",
        "console",
        "error",
        "debug",
        "ios",
        "diagnostics",
        "tracing",
        "developer",
      ],
    },
  ];

  // ---------------------------------------------------------------------
  // Filter index by actual visibility
  // ---------------------------------------------------------------------
  $: visibleIndex = SETTINGS_INDEX.filter(
    (i) =>
      !(i.sectionId === "sync" && !$isLoggedIn) &&
      !(i.sectionId === "shortcuts" && $isMobile) &&
      !(i.targetElementId === "setting-autostart" && $isMobilePlatform) &&
      !(i.sectionId === "logs" && !$appSettings.developerMode),
  );

  // ---------------------------------------------------------------------
  // Search Scoring & Tokenized Ranking
  // ---------------------------------------------------------------------
  function score(item: SettingIndexItem, tokens: string[]): number {
    const title = item.title.toLowerCase();
    let total = 0;
    for (const t of tokens) {
      if (title.startsWith(t)) total += 100;
      else if (title.includes(t)) total += 60;
      else if (item.keywords.some((k) => k.toLowerCase().startsWith(t)))
        total += 40;
      else if (item.keywords.some((k) => k.toLowerCase().includes(t)))
        total += 25;
      else if (item.subtitle?.toLowerCase().includes(t)) total += 10;
      else return 0; // all tokens must match somewhere
    }
    return total;
  }

  $: searchResults = (() => {
    const tokens = searchQuery.toLowerCase().split(/\s+/).filter(Boolean);
    if (!tokens.length) return [];
    return visibleIndex
      .map((item) => ({ item, s: score(item, tokens) }))
      .filter((x) => x.s > 0)
      .sort((a, b) => b.s - a.s)
      .map((x) => x.item);
  })();

  $: if (searchResults) activeIdx = 0;

  // ---------------------------------------------------------------------
  // Keyboard Navigation in Search
  // ---------------------------------------------------------------------
  function onSearchKey(e: KeyboardEvent) {
    if (!searchResults.length) return;
    if (e.key === "ArrowDown") {
      activeIdx = Math.min(activeIdx + 1, searchResults.length - 1);
      e.preventDefault();
    } else if (e.key === "ArrowUp") {
      activeIdx = Math.max(activeIdx - 1, 0);
      e.preventDefault();
    } else if (e.key === "Enter") {
      if (searchResults[activeIdx]) {
        e.preventDefault();
        navigateToSetting(searchResults[activeIdx]);
      }
    } else if (e.key === "Escape") {
      searchQuery = "";
      searchInputEl?.blur();
    }
  }

  function handleSearchOutside(e: MouseEvent) {
    if (searchWrapperRef && !searchWrapperRef.contains(e.target as Node)) {
      searchQuery = "";
    }
  }

  // ---------------------------------------------------------------------
  // Navigation to Setting (Instant scroll + glow flash)
  // ---------------------------------------------------------------------
  async function navigateToSetting(item: SettingIndexItem) {
    activeTab = item.tab;
    mobileDetailTab = item.tab;
    showEqEditor = false;
    mobileSearchOpen = false;
    mobileSubpage = resolveMobileSubpage(item.tab, item.targetElementId, item.sectionId);

    if (item.isAdvanced) {
      if (item.tab === "skins") {
        skinsAdvancedOpen = true;
      } else {
        appearanceAdvancedOpen = true;
      }
    }
    if (
      item.targetElementId?.includes("metadata") ||
      item.targetElementId?.includes("cover") ||
      item.targetElementId?.includes("enricher")
    ) {
      storageMetadataOpen = true;
    }

    searchQuery = "";

    try {
      localStorage.setItem("audion_settings_tab", item.tab);
    } catch {}

    await tick();
    requestAnimationFrame(() => {
      let targetEl: HTMLElement | null = null;
      if (item.targetElementId) {
        targetEl = document.getElementById(item.targetElementId);
      }
      if (!targetEl) {
        targetEl = document.querySelector(
          `[aria-labelledby="${item.sectionId}-heading"]`,
        );
      }
      if (targetEl) {
        const pane = targetEl.closest(".settings-pane") as HTMLElement | null;
        if (pane) {
          const paneRect = pane.getBoundingClientRect();
          const targetRect = targetEl.getBoundingClientRect();
          const targetTopRelativeToPane =
            targetRect.top - paneRect.top + pane.scrollTop;
          const centeredScrollTop =
            targetTopRelativeToPane -
            pane.clientHeight / 2 +
            targetRect.height / 2;
          pane.scrollTo({
            top: Math.max(0, centeredScrollTop),
            behavior: "smooth",
          });
        } else {
          targetEl.scrollIntoView({ behavior: "smooth", block: "center" });
        }

        targetEl.classList.remove("setting-highlight-flash");
        void targetEl.offsetWidth; // Force reflow
        targetEl.classList.add("setting-highlight-flash");
        setTimeout(() => {
          targetEl?.classList.remove("setting-highlight-flash");
        }, 2200);
      }
    });
  }

  function switchTab(id: string) {
    activeTab = id;
    mobileDetailTab = id;
    mobileSubpage = null;
    mobileSearchOpen = false;
    showEqEditor = false;
    try {
      localStorage.setItem("audion_settings_tab", id);
    } catch {}
  }

  async function applyPendingNavigation(target: SettingsDeepLinkTarget) {
    pendingSettingsTarget.set(null);
    activeTab = target.tab;
    mobileDetailTab = target.tab;
    showEqEditor = Boolean(target.openEqEditor);
    mobileSearchOpen = false;
    mobileSubpage = target.openEqEditor
      ? null
      : resolveMobileSubpage(target.tab, target.targetElementId);
    searchQuery = "";

    try {
      localStorage.setItem("audion_settings_tab", target.tab);
    } catch {}

    if (!target.targetElementId || target.openEqEditor) return;

    await tick();
    requestAnimationFrame(() => {
      const targetEl = target.targetElementId
        ? document.getElementById(target.targetElementId)
        : null;
      if (!targetEl) return;

      const pane = targetEl.closest(".settings-pane") as HTMLElement | null;
      if (pane) {
        const paneRect = pane.getBoundingClientRect();
        const targetRect = targetEl.getBoundingClientRect();
        const targetTopRelativeToPane =
          targetRect.top - paneRect.top + pane.scrollTop;
        const centeredScrollTop =
          targetTopRelativeToPane -
          pane.clientHeight / 2 +
          targetRect.height / 2;
        pane.scrollTo({
          top: Math.max(0, centeredScrollTop),
          behavior: "smooth",
        });
      } else {
        targetEl.scrollIntoView({ behavior: "smooth", block: "center" });
      }

      targetEl.classList.remove("setting-highlight-flash");
      void targetEl.offsetWidth;
      targetEl.classList.add("setting-highlight-flash");
      setTimeout(() => {
        targetEl.classList.remove("setting-highlight-flash");
      }, 2200);
    });
  }

  $: if ($pendingSettingsTarget) {
    void applyPendingNavigation($pendingSettingsTarget);
  }

  function onTabKeydown(e: KeyboardEvent, index: number) {
    let nextIndex = index;
    if (e.key === "ArrowDown") {
      e.preventDefault();
      nextIndex = (index + 1) % visibleTabs.length;
    } else if (e.key === "ArrowUp") {
      e.preventDefault();
      nextIndex = (index - 1 + visibleTabs.length) % visibleTabs.length;
    } else if (e.key === "Home") {
      e.preventDefault();
      nextIndex = 0;
    } else if (e.key === "End") {
      e.preventDefault();
      nextIndex = visibleTabs.length - 1;
    }
    if (nextIndex !== index && visibleTabs[nextIndex]) {
      switchTab(visibleTabs[nextIndex].id);
      const btn = document.getElementById(`tab-${visibleTabs[nextIndex].id}`);
      btn?.focus();
    }
  }

  function handleWindowKeydown(e: KeyboardEvent) {
    if (e.key !== "Escape" || searchQuery.trim()) return;
    const tag = (e.target as HTMLElement | null)?.tagName;
    if (tag === "INPUT" || tag === "TEXTAREA" || tag === "SELECT") return;
    if (showEqEditor) {
      e.preventDefault();
      showEqEditor = false;
    } else if (!isDesktopView && mobileSubpage !== null) {
      e.preventDefault();
      mobileSubpage = null;
    } else if (!isDesktopView && mobileDetailTab !== null) {
      e.preventDefault();
      mobileDetailTab = null;
      mobileSearchOpen = false;
    }
  }

  // ---------------------------------------------------------------------
  // Lifecycle & Persistence
  // ---------------------------------------------------------------------
  $: if (showEqEditor || ($isMobile && (mobileDetailTab !== null || mobileSubpage !== null))) {
    if (!unregisterBackHandler) {
      unregisterBackHandler = registerBackHandler(() => {
        if (showEqEditor) {
          showEqEditor = false;
          return true;
        }
        if ($isMobile && mobileSubpage !== null) {
          mobileSubpage = null;
          return true;
        }
        if ($isMobile && mobileDetailTab !== null) {
          mobileDetailTab = null;
          mobileSearchOpen = false;
          return true;
        }
        return false;
      });
    }
  } else if (unregisterBackHandler) {
    unregisterBackHandler();
    unregisterBackHandler = null;
  }

  onMount(() => {
    if (typeof document !== "undefined") {
      document.documentElement.setAttribute("data-settings-open", "true");
    }

    // Restore last visited tab from localStorage
    try {
      const savedTab = localStorage.getItem("audion_settings_tab");
      if (savedTab && TABS.some((t) => t.id === savedTab)) {
        activeTab = savedTab;
      }
      // One-shot deep link (e.g. Plugins → Settings → Extensions)
      const directTab = localStorage.getItem("audion_settings_open_tab");
      if (directTab) {
        localStorage.removeItem("audion_settings_open_tab");
        if (TABS.some((t) => t.id === directTab)) switchTab(directTab);
      }
    } catch {}
  });

  onDestroy(() => {
    if (typeof document !== "undefined") {
      document.documentElement.removeAttribute("data-settings-open");
    }
    if (unregisterBackHandler) {
      unregisterBackHandler();
      unregisterBackHandler = null;
    }
  });
</script>

<svelte:window on:mousedown={handleSearchOutside} on:keydown={handleWindowKeydown} />

<div
  class="settings-view"
  class:is-desktop={isDesktopView}
  class:is-mobile={!isDesktopView}
>
  <!-- ================================================================= -->
  <!-- DESKTOP LAYOUT (Two-Pane: Grouped Sidebar Nav + Content Pane)     -->
  <!-- ================================================================= -->
  {#if isDesktopView}
    <div class="settings-desktop-layout">
      <!-- Left Sidebar -->
      <aside class="settings-sidebar">
        <!-- Search Toolbar (sits directly in sidebar bg, no separate band) -->
        <div class="settings-search-wrapper" bind:this={searchWrapperRef}>
          <Icon name="search" size={15} className="search-icon" />
          <input
            type="search"
            class="settings-search-input"
            placeholder={$_("settings.searchSettings", {
              default: "Search settings",
            })}
            bind:value={searchQuery}
            bind:this={searchInputEl}
            on:keydown={onSearchKey}
            role="combobox"
            aria-autocomplete="list"
            aria-expanded={searchResults.length > 0}
            aria-controls="desktop-search-results"
          />
          {#if searchQuery}
            <button
              class="search-clear-btn"
              on:click={() => (searchQuery = "")}
              aria-label={$_("search.searchHistoryClear", {
                default: "Clear search",
              })}
            >
              <Icon name="x" size={13} />
            </button>
          {/if}

          <!-- Search Dropdown Results -->
          {#if searchQuery.trim()}
            <div
              class="settings-search-results"
              id="desktop-search-results"
              role="listbox"
              in:popoverInTransition
              out:popoverOutTransition
            >
              {#if searchResults.length === 0}
                <div class="search-no-results">
                  {$_("settings.noSettingsFound", {
                    values: { query: searchQuery },
                    default: `No settings found matching "${searchQuery}"`,
                  })}
                </div>
              {:else}
                {#each searchResults as res, i}
                  <button
                    class="search-result-item"
                    class:active={i === activeIdx}
                    role="option"
                    aria-selected={i === activeIdx}
                    id={"search-opt-" + i}
                    on:click={() => navigateToSetting(res)}
                  >
                    <div class="search-res-text">
                      <span class="search-res-title">{res.title}</span>
                      {#if res.subtitle}
                        <span class="search-res-subtitle">{res.subtitle}</span>
                      {/if}
                    </div>
                    <span class="search-res-tab">{res.tabLabel}</span>
                  </button>
                {/each}
              {/if}
            </div>
          {/if}
        </div>

        <!-- Grouped Category Navigation -->
        <div
          class="sidebar-grouped-list"
          role="tablist"
          aria-orientation="vertical"
          aria-label="Settings categories"
        >
          {#each groupedTabs as group (group.id)}
            <div class="mobile-category-group">
              <div class="mobile-category-group-label" id={`desktop-group-${group.id}`}>
                {group.label}
              </div>
              <div class="mobile-category-group-card">
                {#each group.tabs as tab (tab.id)}
                  {@const isActive = activeTab === tab.id}
                  {@const flatIdx = visibleTabs.findIndex((t) => t.id === tab.id)}
                  <button
                    id={`tab-${tab.id}`}
                    class="mobile-category-row sidebar-category-row"
                    class:active={isActive}
                    role="tab"
                    aria-selected={isActive}
                    aria-controls={`panel-${tab.id}`}
                    tabindex={isActive ? 0 : -1}
                    on:click={() => switchTab(tab.id)}
                    on:keydown={(e) => onTabKeydown(e, flatIdx)}
                  >
                    <div class="mobile-category-icon-badge" class:active={isActive}>
                      <Icon name={tab.icon} size={16} />
                    </div>
                    <div class="mobile-category-info">
                      <span class="mobile-category-name">{tab.label}</span>
                    </div>
                  </button>
                {/each}
              </div>
            </div>
          {/each}
        </div>
      </aside>

      <!-- Right Main Content Pane -->
      <main class="settings-main-pane">
        {#if showEqEditor}
          <div
            class="settings-pane content-column eq-content-column"
            in:settingsDesktopIn
            out:settingsDesktopOut
          >
            <EqualizerEditor on:back={() => (showEqEditor = false)} />
          </div>
        {:else}
          {#key activeTab}
          <div
            class="settings-pane content-column"
            id={`panel-${activeTab}`}
            role="tabpanel"
            aria-labelledby={`tab-${activeTab}`}
            in:settingsDesktopIn
            out:settingsDesktopOut
          >
            {#if currentTabInfo}
              <header class="category-header">
                <div class="category-header-text">
                  <h1 class="category-title">{currentTabInfo.label}</h1>
                  <p class="category-subtitle">{currentTabInfo.subtitle}</p>
                </div>
              </header>
            {/if}

            <div class="category-sections">
              {#if activeTab === "general"}
                <GeneralSection open={true} />
              {:else if activeTab === "sound"}
                <AudioSection
                  open={true}
                  on:openEqEditor={() => (showEqEditor = true)}
                />
              {:else if activeTab === "playback"}
                <PlaybackSection open={true} />
                <div style="margin-top: var(--spacing-lg);">
                  <LyricsSection open={true} />
                </div>
              {:else if activeTab === "extensions"}
                <ProvidersSection />
              {:else if activeTab === "library"}
                <StorageSection open={true} bind:metadataAdvancedOpen={storageMetadataOpen} />
                <div style="margin-top: var(--spacing-lg);">
                  <ArtistsSection open={true} />
                </div>
                <div style="margin-top: var(--spacing-lg);">
                  <SubsonicSection open={true} />
                </div>
              {:else if activeTab === "appearance"}
                <AppearanceSection
                  open={true}
                  bind:advancedOpen={appearanceAdvancedOpen}
                  on:navigate={(e) => switchTab(e.detail.tab)}
                />
              {:else if activeTab === "skins"}
                <SkinsSection
                  open={true}
                  bind:advancedOpen={skinsAdvancedOpen}
                />
              {:else if activeTab === "account"}
                <AccountSection open={true} />
                {#if $isLoggedIn}
                  <div style="margin-top: var(--spacing-lg);">
                    <SyncSection open={true} />
                  </div>
                {/if}
                <div style="margin-top: var(--spacing-lg);">
                  <ScrobblingSection open={true} />
                </div>
              {:else if activeTab === "privacy"}
                <PrivacySection open={true} />
              {:else if activeTab === "about"}
                <AboutSection open={true} />
              {:else if activeTab === "logs" && $appSettings.developerMode}
                <LogsSection open={true} />
              {/if}
            </div>
          </div>
          {/key}
        {/if}
      </main>
    </div>
  {:else}
  <!-- ================================================================= -->
  <!-- MOBILE LAYOUT (Drill-Down List Pattern)                           -->
  <!-- ================================================================= -->
  <div class="settings-mobile-layout">
      <!-- Mobile Top Navigation Header -->
      {#if !$useDesktopTitleBar || mobileDetailTab !== null || showEqEditor || mobileSubpage !== null}
      <header class="mobile-nav-header">
        {#if mobileDetailTab !== null || showEqEditor || mobileSubpage !== null}
          <div class="mobile-main-title">
            <button
              type="button"
              class="mobile-root-back-btn"
              on:click={() => {
                if (showEqEditor) {
                  showEqEditor = false;
                } else if (mobileSubpage !== null) {
                  mobileSubpage = null;
                } else {
                  mobileDetailTab = null;
                  mobileSearchOpen = false;
                }
              }}
              aria-label={$_("common.back", { default: "Back" })}
            >
              <Icon name="arrow-left" size={22} />
            </button>
            <h1 class="mobile-subpage-title">
              {showEqEditor
                ? $_("settings.equalizer", { default: "Equalizer" })
                : mobileSubpage !== null
                  ? getMobileSubpageTitle(mobileSubpage)
                  : (visibleTabs.find((t) => t.id === mobileDetailTab)?.label ?? "")}
            </h1>
          </div>
          <button
            type="button"
            class="mobile-header-search-btn"
            class:active={mobileSearchOpen}
            on:click={() => {
              mobileSearchOpen = !mobileSearchOpen;
              if (mobileSearchOpen) {
                tick().then(() => searchInputEl?.focus());
              } else {
                searchQuery = "";
              }
            }}
            aria-label={$_("settings.searchSettings", { default: "Search settings" })}
            aria-expanded={mobileSearchOpen}
          >
            <Icon name={mobileSearchOpen ? "x" : "search"} size={18} />
          </button>
        {:else}
          <div class="mobile-main-title">
            <button
              type="button"
              class="mobile-root-back-btn"
              on:click={goBack}
              aria-label={$_("common.back", { default: "Back" })}
            >
              <Icon name="arrow-left" size={22} />
            </button>
            <h1>{$_("settings.title", { default: "Settings" })}</h1>
          </div>
        {/if}
      </header>
      {/if}

      <!-- Mobile Search Bar (always on root list, toggleable inside any detail/subpage) -->
      {#if (mobileDetailTab === null && !showEqEditor) || mobileSearchOpen}
        <div class="mobile-search-bar" bind:this={searchWrapperRef}>
          <div class="settings-search-wrapper">
            <Icon name="search" size={15} className="search-icon" />
            <input
              type="search"
              class="settings-search-input"
              placeholder={$_("settings.searchSettings", {
                default: "Search settings",
              })}
              bind:value={searchQuery}
              bind:this={searchInputEl}
              on:keydown={onSearchKey}
              role="combobox"
              aria-autocomplete="list"
              aria-expanded={searchResults.length > 0}
              aria-controls="mobile-search-results"
            />
            {#if searchQuery}
              <button
                class="search-clear-btn"
                on:click={() => (searchQuery = "")}
                aria-label={$_("search.searchHistoryClear", {
                  default: "Clear search",
                })}
              >
                <Icon name="x" size={13} />
              </button>
            {/if}

            <!-- Search Dropdown -->
            {#if searchQuery.trim()}
              <div
                class="settings-search-results mobile-search-dropdown"
                id="mobile-search-results"
                role="listbox"
                in:popoverInTransition
                out:popoverOutTransition
              >
                {#if searchResults.length === 0}
                  <div class="search-no-results">
                    {$_("settings.noSettingsFound", {
                      values: { query: searchQuery },
                      default: `No settings found matching "${searchQuery}"`,
                    })}
                  </div>
                {:else}
                  {#each searchResults as res, i}
                    <button
                      class="search-result-item"
                      class:active={i === activeIdx}
                      role="option"
                      aria-selected={i === activeIdx}
                      id={"mobile-opt-" + i}
                      on:click={() => navigateToSetting(res)}
                    >
                      <div class="search-res-text">
                        <span class="search-res-title">{res.title}</span>
                        {#if res.subtitle}
                          <span class="search-res-subtitle">{res.subtitle}</span>
                        {/if}
                      </div>
                      <span class="search-res-tab">{res.tabLabel}</span>
                    </button>
                  {/each}
                {/if}
              </div>
            {/if}
          </div>
        </div>
      {/if}

      <!-- Mobile View Body: Drill-Down List vs Detail View vs Subpage (Apple Music iOS push/pop) -->
      <div class="mobile-body-container">
        {#key mobileSettingsKey}
          <div
            class="mobile-settings-stage"
            in:settingsMobileIn
            out:settingsMobileOut
          >
        {#if showEqEditor}
          <div class="settings-pane mobile-detail-pane eq-detail-pane">
            <EqualizerEditor on:back={() => (showEqEditor = false)} />
          </div>
        {:else if mobileDetailTab === null}
          <!-- Drill-down Grouped Category List -->
          <div class="mobile-categories-list">
            {#each groupedTabs as group (group.id)}
              <div class="mobile-category-group">
                <div class="mobile-category-group-label" id={`group-${group.id}`}>
                  {group.label}
                </div>
                <div
                  class="mobile-category-group-card"
                  role="list"
                  aria-labelledby={`group-${group.id}`}
                >
                  {#each group.tabs as tab (tab.id)}
                    <button
                      class="mobile-category-row"
                      on:click={() => {
                        mobileDetailTab = tab.id;
                        mobileSubpage = null;
                        mobileSearchOpen = false;
                        activeTab = tab.id;
                      }}
                      role="listitem"
                    >
                      <div class="mobile-category-icon-badge">
                        <Icon name={tab.icon} size={18} />
                      </div>
                      <div class="mobile-category-info">
                        <span class="mobile-category-name">{tab.label}</span>
                        <span class="mobile-category-sub">{tab.subtitle}</span>
                      </div>
                      <div class="mobile-category-chevron">
                        <Icon name="chevron-right" size={18} />
                      </div>
                    </button>
                  {/each}
                </div>
              </div>
            {/each}
          </div>
        {:else}
          <!-- Category Detail View -->
          <div
            class="settings-pane mobile-detail-pane"
            id={`panel-${mobileDetailTab}`}
            role="tabpanel"
          >
            <div class="category-sections">
              {#if mobileDetailTab === "general"}
                <GeneralSection open={true} />
              {:else if mobileDetailTab === "sound"}
                <AudioSection
                  open={true}
                  on:openEqEditor={() => (showEqEditor = true)}
                />
              {:else if mobileDetailTab === "playback"}
                {#if mobileSubpage === "playback-lyrics"}
                  <LyricsSection open={true} />
                {:else}
                  <PlaybackSection open={true} />
                  <div class="mobile-category-group-card mobile-inline-drill-card" role="group">
                    <button
                      type="button"
                      class="mobile-category-row"
                      on:click={() => (mobileSubpage = "playback-lyrics")}
                    >
                      <div class="mobile-category-icon-badge">
                        <Icon name="lyrics" size={18} />
                      </div>
                      <div class="mobile-category-info">
                        <span class="mobile-category-name">{$_("settings.lyrics", { default: "Lyrics & Providers" })}</span>
                        <span class="mobile-category-sub">{$_("settings.lyricsSubtitle", { default: "Auto-fetch, provider priority & cache" })}</span>
                      </div>
                      <div class="mobile-category-chevron">
                        <Icon name="chevron-right" size={18} />
                      </div>
                    </button>
                  </div>
                {/if}
              {:else if mobileDetailTab === "extensions"}
                <ProvidersSection />
              {:else if mobileDetailTab === "library"}
                {#if mobileSubpage === "library-folders"}
                  <StorageSection open={true} sectionFilter="folders" />
                {:else if mobileSubpage === "library-metadata"}
                  <StorageSection open={true} sectionFilter="metadata" />
                {:else if mobileSubpage === "library-artists"}
                  <ArtistsSection open={true} />
                {:else if mobileSubpage === "library-subsonic"}
                  <SubsonicSection open={true} />
                {:else}
                  <div class="mobile-category-group-card" role="group" aria-label={$_("settings.library", { default: "Library" })}>
                    <button type="button" class="mobile-category-row" on:click={() => (mobileSubpage = "library-folders")}>
                      <div class="mobile-category-icon-badge">
                        <Icon name="folder" size={18} />
                      </div>
                      <div class="mobile-category-info">
                        <span class="mobile-category-name">{$_("settings.storage", { default: "Music Folders & Storage" })}</span>
                        <span class="mobile-category-sub">{$_("settings.storageSubtitle", { default: "Local folders, downloads & LAN transfer" })}</span>
                      </div>
                      <div class="mobile-category-chevron"><Icon name="chevron-right" size={18} /></div>
                    </button>
                    <button type="button" class="mobile-category-row" on:click={() => (mobileSubpage = "library-metadata")}>
                      <div class="mobile-category-icon-badge">
                        <Icon name="tag" size={18} />
                      </div>
                      <div class="mobile-category-info">
                        <span class="mobile-category-name">{$_("settings.metadataAndCovers", { default: "Tags, Metadata & Cover Art" })}</span>
                        <span class="mobile-category-sub">{$_("settings.metadataManagementDesc", { default: "Embedded tags, online enrichment & covers" })}</span>
                      </div>
                      <div class="mobile-category-chevron"><Icon name="chevron-right" size={18} /></div>
                    </button>
                    <button type="button" class="mobile-category-row" on:click={() => (mobileSubpage = "library-artists")}>
                      <div class="mobile-category-icon-badge">
                        <Icon name="users" size={18} />
                      </div>
                      <div class="mobile-category-info">
                        <span class="mobile-category-name">{$_("settings.artists", { default: "Artist Parsing & Separators" })}</span>
                        <span class="mobile-category-sub">{$_("settings.artistSplitRulesDesc", { default: "Multi-artist delimiters & album artist rules" })}</span>
                      </div>
                      <div class="mobile-category-chevron"><Icon name="chevron-right" size={18} /></div>
                    </button>
                    <button type="button" class="mobile-category-row" on:click={() => (mobileSubpage = "library-subsonic")}>
                      <div class="mobile-category-icon-badge">
                        <Icon name="server" size={18} />
                      </div>
                      <div class="mobile-category-info">
                        <span class="mobile-category-name">{$_("settings.subsonic", { default: "Subsonic / Navidrome Server" })}</span>
                        <span class="mobile-category-sub">{$_("settings.subsonicSubtitle", { default: "Remote server URL, credentials & bitrate" })}</span>
                      </div>
                      <div class="mobile-category-chevron"><Icon name="chevron-right" size={18} /></div>
                    </button>
                  </div>
                {/if}
              {:else if mobileDetailTab === "appearance"}
                <AppearanceSection
                  open={true}
                  bind:advancedOpen={appearanceAdvancedOpen}
                  {mobileSubpage}
                  on:openSubpage={(e) => (mobileSubpage = e.detail)}
                  on:navigate={(e) => {
                    mobileSubpage = null;
                    mobileDetailTab = e.detail.tab;
                    activeTab = e.detail.tab;
                  }}
                />
              {:else if mobileDetailTab === "skins"}
                <SkinsSection
                  open={true}
                  bind:advancedOpen={skinsAdvancedOpen}
                />
              {:else if mobileDetailTab === "account"}
                {#if mobileSubpage === "account-profile"}
                  <AccountSection open={true} />
                {:else if mobileSubpage === "account-sync" && $isLoggedIn}
                  <SyncSection open={true} />
                {:else if mobileSubpage === "account-scrobbling"}
                  <ScrobblingSection open={true} />
                {:else}
                  <div class="mobile-category-group-card" role="group" aria-label={$_("settings.account", { default: "Account" })}>
                    <button type="button" class="mobile-category-row" on:click={() => (mobileSubpage = "account-profile")}>
                      <div class="mobile-category-icon-badge">
                        <Icon name="user" size={18} />
                      </div>
                      <div class="mobile-category-info">
                        <span class="mobile-category-name">{$_("settings.account", { default: "Account & Profile" })}</span>
                        <span class="mobile-category-sub">{$isLoggedIn ? "Signed in · manage profile & session" : "Sign in to sync your library & playlists"}</span>
                      </div>
                      <div class="mobile-category-chevron"><Icon name="chevron-right" size={18} /></div>
                    </button>
                    {#if $isLoggedIn}
                      <button type="button" class="mobile-category-row" on:click={() => (mobileSubpage = "account-sync")}>
                        <div class="mobile-category-icon-badge">
                          <Icon name="refresh-cw" size={18} />
                        </div>
                        <div class="mobile-category-info">
                          <span class="mobile-category-name">{$_("settings.sync", { default: "Cloud Sync" })}</span>
                          <span class="mobile-category-sub">Sync likes, playlists &amp; listening history</span>
                        </div>
                        <div class="mobile-category-chevron"><Icon name="chevron-right" size={18} /></div>
                      </button>
                    {/if}
                    <button type="button" class="mobile-category-row" on:click={() => (mobileSubpage = "account-scrobbling")}>
                      <div class="mobile-category-icon-badge">
                        <Icon name="activity" size={18} />
                      </div>
                      <div class="mobile-category-info">
                        <span class="mobile-category-name">{$_("settings.scrobbling", { default: "Scrobbling (Last.fm & ListenBrainz)" })}</span>
                        <span class="mobile-category-sub">API credentials &amp; scrobble preferences</span>
                      </div>
                      <div class="mobile-category-chevron"><Icon name="chevron-right" size={18} /></div>
                    </button>
                  </div>
                {/if}
              {:else if mobileDetailTab === "privacy"}
                <PrivacySection open={true} />
              {:else if mobileDetailTab === "about"}
                <AboutSection open={true} />
              {:else if mobileDetailTab === "logs" && $appSettings.developerMode}
                <LogsSection open={true} />
              {/if}
            </div>
          </div>
        {/if}
          </div>
        {/key}
      </div>
    </div>
  {/if}
</div>

<style>
  /* ── Root View ── */
  .settings-view {
    height: 100%;
    min-height: 0;
    display: flex;
    flex-direction: column;
    overflow: hidden;
    background: var(--bg-base);
    position: relative;
    z-index: 10;
    isolation: isolate;
  }

  :global(html[data-settings-open="true"] #audion-effect-layer) {
    opacity: 0 !important;
    pointer-events: none !important;
  }

  /* ═════════════════════════════════════════════════════════════════ */
  /* DESKTOP LAYOUT STYLES (Sidebar + Content Column)                  */
  /* ═════════════════════════════════════════════════════════════════ */
  .settings-desktop-layout {
    display: flex;
    height: 100%;
    min-height: 0;
    width: 100%;
    overflow: hidden;
  }

  /* Left Sidebar */
  .settings-sidebar {
    width: 280px;
    flex-shrink: 0;
    border-right: 1px solid rgba(255, 255, 255, 0.06);
    background: var(--sidebar-bg, var(--bg-base));
    display: flex;
    flex-direction: column;
    padding: 20px 14px;
    gap: 16px;
    overflow-y: auto;
  }

  /* Search Toolbar inside Sidebar */
  .settings-search-wrapper {
    position: relative;
    display: flex;
    align-items: center;
    width: 100%;
  }

  .settings-search-wrapper :global(.search-icon) {
    position: absolute;
    left: 10px;
    color: var(--text-subdued);
    pointer-events: none;
  }

  .settings-search-input {
    width: 100%;
    height: 36px;
    padding: 0 32px 0 32px;
    background: var(--bg-surface);
    border: 1px solid transparent;
    border-radius: var(--radius-md, 8px);
    color: var(--text-primary);
    font-size: 0.8125rem;
    outline: none;
    transition:
      border-color var(--transition-fast),
      background var(--transition-fast);
  }

  .settings-search-input:hover {
    border-color: rgba(255, 255, 255, 0.08);
  }

  .settings-search-input:focus {
    border-color: var(--accent-primary);
    background: var(--bg-elevated);
  }

  .settings-search-input::placeholder {
    color: var(--text-subdued);
  }

  .search-clear-btn {
    position: absolute;
    right: 6px;
    display: flex;
    align-items: center;
    justify-content: center;
    width: 24px;
    height: 24px;
    min-width: 24px;
    min-height: 24px;
    padding: 0;
    border-radius: 50%;
    background: var(--surface-subtle, rgba(255, 255, 255, 0.1));
    border: none;
    color: var(--text-secondary);
    cursor: pointer;
  }

  .search-clear-btn:hover {
    color: var(--text-primary);
    background: var(--surface-subtle-hover, rgba(255, 255, 255, 0.2));
  }

  /* Search Results Dropdown */
  .settings-search-results {
    position: absolute;
    top: calc(100% + 6px);
    left: 0;
    right: 0;
    background: var(--bg-elevated);
    border: 1px solid var(--border-color);
    border-radius: var(--radius-md, 8px);
    box-shadow: 0 10px 28px rgba(0, 0, 0, 0.4);
    max-height: 340px;
    overflow-y: auto;
    display: flex;
    flex-direction: column;
    z-index: 200;
  }

  .search-no-results {
    padding: 16px;
    font-size: 0.8125rem;
    color: var(--text-subdued);
    text-align: center;
  }

  .search-result-item {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 10px;
    padding: 9px 12px;
    border: none;
    background: transparent;
    border-bottom: 1px solid var(--border-color);
    cursor: pointer;
    text-align: left;
    transition: background var(--transition-fast);
  }

  .search-result-item:last-child {
    border-bottom: none;
  }

  .search-result-item:hover,
  .search-result-item.active {
    background: var(--bg-highlight);
  }

  .search-res-text {
    display: flex;
    flex-direction: column;
    gap: 2px;
    min-width: 0;
  }

  .search-res-title {
    font-size: 0.8125rem;
    font-weight: 500;
    color: var(--text-primary);
  }

  .search-res-subtitle {
    font-size: 0.71875rem;
    color: var(--text-subdued);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .search-res-tab {
    font-size: 0.6875rem;
    color: var(--text-subdued);
    background: var(--bg-surface);
    padding: 2px 6px;
    border-radius: 4px;
    border: 1px solid var(--border-color);
    flex-shrink: 0;
  }

  /* Sidebar Grouped Navigation */
  .sidebar-grouped-list {
    display: flex;
    flex-direction: column;
    gap: 16px;
  }

  .sidebar-category-row {
    min-height: 46px;
    padding: 9px 12px;
    gap: 10px;
  }

  .sidebar-category-row:focus-visible {
    outline: 2px solid var(--accent-primary);
    outline-offset: -2px;
  }

  .sidebar-category-row.active {
    background: var(--bg-highlight);
  }

  .sidebar-category-row.active .mobile-category-name {
    color: var(--text-primary);
    font-weight: 600;
  }

  .mobile-category-icon-badge.active {
    background: var(--accent-subtle);
    color: var(--accent-primary);
  }

  /* Right Main Content Column */
  .settings-main-pane {
    flex: 1;
    min-width: 0;
    height: 100%;
    overflow: hidden;
    position: relative;
    display: grid;
    grid-template-columns: 1fr;
    grid-template-rows: 1fr;
  }

  .content-column {
    grid-area: 1 / 1;
    width: 100%;
    height: 100%;
    min-height: 0;
    overflow-y: auto;
    margin: 0;
    padding: 32px 40px calc(var(--player-height, 80px) + 50px);
    box-sizing: border-box;
  }

  .content-column.eq-content-column {
    max-width: 920px;
    padding: 24px 40px 28px;
    overflow: hidden;
    display: flex;
    flex-direction: column;
  }

  .category-header {
    margin-bottom: 24px;
    padding-bottom: 16px;
    border-bottom: 1px solid rgba(255, 255, 255, 0.06);
  }

  .category-title {
    font-size: 1.5rem;
    font-weight: 700;
    color: var(--text-primary);
    letter-spacing: -0.02em;
    margin: 0 0 4px 0;
  }

  .category-subtitle {
    font-size: 0.875rem;
    color: var(--text-subdued);
    margin: 0;
  }

  .category-sections {
    display: flex;
    flex-direction: column;
  }

  /* ═════════════════════════════════════════════════════════════════ */
  /* MOBILE LAYOUT STYLES (Drill-Down List Pattern)                    */
  /* ═════════════════════════════════════════════════════════════════ */
  .settings-mobile-layout {
    display: flex;
    flex-direction: column;
    height: 100%;
    min-height: 0;
    width: 100%;
    overflow: hidden;
  }

  .mobile-nav-header {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
    padding: 12px calc(16px + var(--safe-area-right, 0px)) 12px calc(16px + var(--safe-area-left, 0px));
    border-bottom: 1px solid var(--border-color);
    background: var(--bg-surface);
    flex-shrink: 0;
    min-height: 52px;
  }

  .mobile-main-title {
    display: flex;
    align-items: center;
    gap: 4px;
    min-width: 0;
    flex: 1;
  }

  .mobile-header-search-btn {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    width: 40px;
    height: 40px;
    min-width: 40px;
    min-height: 40px;
    border-radius: var(--radius-full, 9999px);
    background: transparent;
    border: none;
    color: var(--text-secondary);
    cursor: pointer;
    flex-shrink: 0;
    -webkit-tap-highlight-color: transparent;
    transition: background var(--transition-fast), color var(--transition-fast);
  }

  .mobile-header-search-btn:hover,
  .mobile-header-search-btn:active,
  .mobile-header-search-btn.active {
    background: var(--surface-subtle-hover, var(--bg-highlight));
    color: var(--text-primary);
  }

  .mobile-inline-drill-card {
    margin-top: var(--spacing-md, 16px);
  }

  .mobile-root-back-btn {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    width: 44px;
    height: 44px;
    min-width: 44px;
    min-height: 44px;
    margin-left: -10px;
    background: none;
    border: none;
    border-radius: var(--radius-full, 9999px);
    color: var(--text-primary);
    cursor: pointer;
    -webkit-tap-highlight-color: transparent;
  }

  .mobile-root-back-btn:hover,
  .mobile-root-back-btn:active {
    background: var(--surface-subtle-hover, var(--bg-highlight));
  }

  .mobile-main-title h1 {
    font-size: 1.25rem;
    font-weight: 700;
    margin: 0;
    color: var(--text-primary);
  }

  .mobile-main-title .mobile-subpage-title {
    font-size: 1.125rem;
    font-weight: 600;
    letter-spacing: -0.01em;
  }

  .mobile-search-bar {
    padding: 10px calc(14px + var(--safe-area-right, 0px)) 10px calc(14px + var(--safe-area-left, 0px));
    border-bottom: 1px solid var(--border-color);
    background: var(--bg-base);
    flex-shrink: 0;
  }

  .settings-mobile-layout .settings-search-input {
    min-height: 44px;
    padding-right: 44px;
    font-size: 16px;
  }

  .settings-mobile-layout .search-clear-btn {
    right: 0;
    width: 44px;
    height: 44px;
    min-width: 44px;
    min-height: 44px;
    background: transparent;
  }

  .settings-mobile-layout .search-result-item {
    min-height: 44px;
  }

  .mobile-search-dropdown {
    left: 10px;
    right: 10px;
    max-height: min(280px, 45dvh);
  }

  .mobile-body-container {
    flex: 1;
    min-height: 0;
    position: relative;
    overflow: hidden;
    display: grid;
    grid-template-columns: 1fr;
    grid-template-rows: 1fr;
  }

  .mobile-settings-stage {
    grid-area: 1 / 1;
    width: 100%;
    height: 100%;
    min-height: 0;
    display: flex;
    flex-direction: column;
    overflow: hidden;
    background: var(--bg-base);
    will-change: transform, opacity;
    backface-visibility: hidden;
    -webkit-backface-visibility: hidden;
  }

  .mobile-categories-list,
  .mobile-detail-pane {
    flex: 1;
    width: 100%;
    height: 100%;
    min-height: 0;
    overflow-y: auto;
    overflow-x: hidden;
    background: var(--bg-base);
    position: relative;
    z-index: 1;
  }

  .mobile-detail-pane {
    z-index: 2;
  }

  .mobile-detail-pane.eq-detail-pane {
    z-index: 3;
  }

  /* Drill-Down Grouped Categories List */
  .mobile-categories-list {
    display: flex;
    flex-direction: column;
    padding: 12px calc(14px + var(--safe-area-right, 0px)) 16px calc(14px + var(--safe-area-left, 0px));
    gap: 18px;
    scrollbar-width: none;
  }

  .mobile-categories-list::-webkit-scrollbar {
    display: none;
  }

  .mobile-category-group {
    display: flex;
    flex-direction: column;
    gap: 10px;
  }

  .mobile-category-group-label {
    font-size: 0.72rem;
    font-weight: 600;
    color: var(--text-secondary);
    text-transform: uppercase;
    letter-spacing: 0.06em;
    padding: 0 4px;
  }

  .mobile-category-group-card {
    display: flex;
    flex-direction: column;
    background: var(--bg-surface);
    border: 1px solid transparent;
    border-radius: var(--radius-md, 10px);
    overflow: hidden;
    transition: border-color var(--transition-fast);
  }

  .mobile-category-group-card:hover,
  .mobile-category-group-card:focus-within {
    border-color: rgba(255, 255, 255, 0.08);
  }

  .mobile-category-row {
    display: flex;
    align-items: center;
    gap: 12px;
    padding: 13px 14px;
    min-height: 58px;
    background: transparent;
    border: none;
    border-bottom: 1px solid rgba(255, 255, 255, 0.06);
    cursor: pointer;
    text-align: left;
    transition: background var(--transition-fast);
    width: 100%;
  }

  .mobile-category-row:last-child {
    border-bottom: none;
  }

  .mobile-category-row:hover,
  .mobile-category-row:active {
    background: var(--bg-highlight);
  }

  .mobile-category-icon-badge {
    display: flex;
    align-items: center;
    justify-content: center;
    width: 34px;
    height: 34px;
    border-radius: 8px;
    background: rgba(255, 255, 255, 0.04);
    color: var(--text-secondary);
    flex-shrink: 0;
  }

  .mobile-category-info {
    display: flex;
    flex-direction: column;
    gap: 2px;
    flex: 1;
    min-width: 0;
  }

  .mobile-category-name {
    font-size: 0.9375rem;
    font-weight: 500;
    color: var(--text-primary);
  }

  .mobile-category-sub {
    font-size: 0.75rem;
    color: var(--text-subdued);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .mobile-category-chevron {
    color: var(--text-subdued);
    display: flex;
    align-items: center;
    opacity: 0.7;
  }

  .mobile-detail-pane {
    padding: 14px calc(14px + var(--safe-area-right, 0px)) 16px calc(14px + var(--safe-area-left, 0px));
    scrollbar-width: none;
  }

  .mobile-detail-pane::-webkit-scrollbar {
    display: none;
  }

  /* Glow highlight animation when navigating directly to setting item */
  :global(.setting-highlight-flash) {
    animation: setting-flash 2.2s ease-out forwards;
    border-radius: var(--radius-md, 8px);
  }

  @keyframes setting-flash {
    0% {
      outline: 2px solid var(--accent-primary);
      box-shadow: 0 0 16px var(--accent-primary);
      background-color: var(--bg-highlight);
    }
    50% {
      outline: 2px solid var(--accent-primary);
      box-shadow: 0 0 12px var(--accent-primary);
      background-color: var(--bg-highlight);
    }
    100% {
      outline: 2px solid transparent;
      box-shadow: none;
      background-color: transparent;
    }
  }

  /* Desktop section style override */
  :global(.is-desktop .settings-section) {
    border-bottom: none;
  }

  :global(.is-desktop .accordion-trigger) {
    cursor: default;
    pointer-events: none;
    padding: var(--spacing-xs) 0;
    background: none !important;
    border-bottom: 1px solid var(--border-color);
    margin-bottom: var(--spacing-sm);
  }

  :global(.is-desktop .accordion-chevron) {
    display: none;
  }

  :global(.is-desktop .accordion-title) {
    font-size: 1.05rem;
    font-weight: 600;
  }
</style>
