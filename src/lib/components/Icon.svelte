<script lang="ts">
  import {
    Play,
    Pause,
    SkipBack,
    SkipForward,
    Shuffle,
    Repeat,
    Repeat1,
    VolumeX,
    Volume1,
    Volume2,
    Heart,
    Home,
    Music,
    Music2,
    Disc3,
    Disc,
    User,
    Users,
    ListMusic,
    ListStart,
    ListPlus,
    Search,
    List,
    Mic2,
    Plug,
    Cast,
    Moon,
    Timer,
    Pin,
    Power,
    RefreshCw,
    RotateCcw,
    Cloud,
    CloudOff,
    CheckCircle,
    Info,
    AlertTriangle,
    AlertCircle,
    Check,
    X,
    Loader2,
    ChevronDown,
    ChevronUp,
    ChevronLeft,
    ChevronRight,
    GripVertical,
    Download,
    CircleArrowDown,
    Upload,
    Maximize2,
    Minimize2,
    Sparkles,
    Speaker,
    Headphones,
    Settings,
    Folder,
    Trash2,
    Pencil,
    ExternalLink,
    Plus,
    Minus,
    Eye,
    EyeOff,
    Globe,
    Gem,
    Keyboard,
    Zap,
    HelpCircle,
    Copy,
    MoreVertical,
    MoreHorizontal,
    Shield,
    Radio,
    Wifi,
    QrCode,
    Camera,
    Flame,
    Compass,
    Library,
    Sliders,
    ArrowUpDown,
    Clock,
    Share2,
    FileText,
    Monitor,
    Server,
    Smartphone,
    BarChart2,
    Star,
    ArrowLeft,
    ArrowRight,
    ArrowUp,
    ArrowDown,
    Tag,
    Palette,
    MessageCircle,
    Image,
    Film,
    Grid,
    Cpu,
    Bookmark,
    BookmarkCheck,
    BookmarkPlus,
    Save,
    File,
    Activity,
    Mail,
    HardDrive
  } from 'lucide-svelte';
  import Github from './icons/Github.svelte';
  import Notch from './icons/Notch.svelte';
  import Floating from './icons/Floating.svelte';

  export let name:
    | 'cloud'
    | 'server'
    | 'tag'
    | 'palette'
    | 'arrow-left'
    | 'arrow-right'
    | 'arrow-up'
    | 'arrow-down'
    | 'play'
    | 'pause'
    | 'skip-back'
    | 'skip-forward'
    | 'shuffle'
    | 'repeat'
    | 'repeat-1'
    | 'volume-x'
    | 'volume-mute'
    | 'volume-1'
    | 'volume-low'
    | 'volume-2'
    | 'volume'
    | 'heart'
    | 'heart-filled'
    | 'home'
    | 'music'
    | 'music-2'
    | 'disc'
    | 'disc-3'
    | 'user'
    | 'users'
    | 'list-music'
    | 'playlist'
    | 'play-next'
    | 'queue-add'
    | 'search'
    | 'queue'
    | 'list'
    | 'lyrics'
    | 'mic-2'
    | 'plugin'
    | 'connect'
    | 'cast'
    | 'sleep-timer'
    | 'moon'
    | 'timer'
    | 'pin'
    | 'power'
    | 'sync'
    | 'refresh'
    | 'sync-error'
    | 'cloud-off'
    | 'check-circle'
    | 'info'
    | 'alert-triangle'
    | 'alert-circle'
    | 'check'
    | 'x'
    | 'loader'
    | 'chevron-down'
    | 'chevron-up'
    | 'chevron-left'
    | 'chevron-right'
    | 'drag-handle'
    | 'downloaded'
    | 'download'
    | 'upload'
    | 'fullscreen'
    | 'maximize'
    | 'maximize-2'
    | 'minimize'
    | 'minimize-2'
    | 'notch'
    | 'floating'
    | 'refresh-cw'
    | 'message-circle'
    | 'github'
    | 'image'
    | 'film'
    | 'sparkles'
    | 'speaker'
    | 'headphone'
    | 'headphones'
    | 'settings'
    | 'folder'
    | 'trash'
    | 'edit'
    | 'external-link'
    | 'plus'
    | 'minus'
    | 'eye'
    | 'eye-off'
    | 'globe'
    | 'gem'
    | 'keyboard'
    | 'zap'
    | 'help-circle'
    | 'copy'
    | 'more-vertical'
    | 'more-horizontal'
    | 'shield'
    | 'radio'
    | 'wifi'
    | 'qr-code'
    | 'camera'
    | 'flame'
    | 'compass'
    | 'library'
    | 'sliders'
    | 'arrow-up-down'
    | 'clock'
    | 'share'
    | 'file'
    | 'file-text'
    | 'activity'
    | 'monitor'
    | 'smartphone'
    | 'hard-drive'
    | 'mail'
    | 'rotate-ccw'
    | 'bar-chart'
    | 'bar-chart-2'
    | 'bookmark'
    | 'bookmark-check'
    | 'bookmark-plus'
    | 'cpu'
    | 'grid'
    | 'save'
    | 'star'
    | string;

  export let size: number | string = 16;
  export let strokeWidth: number = 2;
  export let className: string = '';
  export let fill: string | undefined = undefined;
  export let spin: boolean = false;

  const sizeMap: Record<string, number> = {
    xs: 12,
    sm: 14,
    md: 16,
    lg: 20,
    xl: 24,
    '2xl': 32
  };

  $: px = typeof size === 'number' ? size : (sizeMap[size] ?? 16);

  const iconMap: Record<string, any> = {
    play: Play,
    pause: Pause,
    'skip-back': SkipBack,
    'skip-forward': SkipForward,
    shuffle: Shuffle,
    repeat: Repeat,
    'repeat-1': Repeat1,
    'volume-x': VolumeX,
    'volume-mute': VolumeX,
    'volume-1': Volume1,
    'volume-low': Volume1,
    'volume-2': Volume2,
    volume: Volume2,
    heart: Heart,
    'heart-filled': Heart,
    home: Home,
    music: Music,
    'music-2': Music2,
    disc: Disc,
    'disc-3': Disc3,
    user: User,
    users: Users,
    'list-music': ListMusic,
    playlist: ListMusic,
    'play-next': ListStart,
    'queue-add': ListPlus,
    search: Search,
    queue: List,
    list: List,
    lyrics: Mic2,
    'mic-2': Mic2,
    plugin: Plug,
    connect: Cast,
    cast: Cast,
    'sleep-timer': Moon,
    moon: Moon,
    timer: Timer,
    pin: Pin,
    power: Power,
    sync: RefreshCw,
    refresh: RefreshCw,
    'refresh-cw': RefreshCw,
    'rotate-ccw': RotateCcw,
    'sync-error': AlertCircle,
    'cloud-off': CloudOff,
    cloud: Cloud,
    server: Server,
    'check-circle': CheckCircle,
    info: Info,
    'alert-triangle': AlertTriangle,
    'alert-circle': AlertCircle,
    check: Check,
    x: X,
    loader: Loader2,
    'chevron-down': ChevronDown,
    'chevron-up': ChevronUp,
    'chevron-left': ChevronLeft,
    'chevron-right': ChevronRight,
    'drag-handle': GripVertical,
    downloaded: CircleArrowDown,
    download: Download,
    upload: Upload,
    fullscreen: Maximize2,
    maximize: Maximize2,
    'maximize-2': Maximize2,
    minimize: Minimize2,
    'minimize-2': Minimize2,
    image: Image,
    film: Film,
    'message-circle': MessageCircle,
    sparkles: Sparkles,
    speaker: Speaker,
    headphone: Headphones,
    headphones: Headphones,
    settings: Settings,
    folder: Folder,
    trash: Trash2,
    edit: Pencil,
    'external-link': ExternalLink,
    plus: Plus,
    minus: Minus,
    eye: Eye,
    'eye-off': EyeOff,
    globe: Globe,
    gem: Gem,
    keyboard: Keyboard,
    zap: Zap,
    'help-circle': HelpCircle,
    copy: Copy,
    'more-vertical': MoreVertical,
    'more-horizontal': MoreHorizontal,
    shield: Shield,
    radio: Radio,
    wifi: Wifi,
    'qr-code': QrCode,
    camera: Camera,
    flame: Flame,
    compass: Compass,
    library: Library,
    sliders: Sliders,
    'arrow-up-down': ArrowUpDown,
    clock: Clock,
    share: Share2,
    file: File,
    'file-text': FileText,
    activity: Activity,
    monitor: Monitor,
    smartphone: Smartphone,
    'hard-drive': HardDrive,
    mail: Mail,
    'bar-chart': BarChart2,
    'bar-chart-2': BarChart2,
    star: Star,
    'arrow-left': ArrowLeft,
    'arrow-right': ArrowRight,
    'arrow-up': ArrowUp,
    'arrow-down': ArrowDown,
    tag: Tag,
    palette: Palette,
    grid: Grid,
    cpu: Cpu,
    bookmark: Bookmark,
    'bookmark-check': BookmarkCheck,
    'bookmark-plus': BookmarkPlus,
    save: Save,
    github: Github,
    notch: Notch,
    floating: Floating
  };

  $: if (import.meta.env?.DEV && name && !(name in iconMap)) {
    console.warn(`[Icon] Unknown icon name "${name}", falling back to HelpCircle`);
  }
  $: component = iconMap[name] || HelpCircle;
  $: isFilledHeart = name === 'heart-filled';
  $: isSpin = spin || name === 'loader';
</script>

<svelte:component
  this={component}
  size={px}
  {strokeWidth}
  fill={fill ?? (isFilledHeart ? 'currentColor' : 'none')}
  class="{className} {isSpin ? 'icon-spin' : ''}"
  aria-hidden="true"
/>

<style>
  @keyframes icon-spin-anim {
    to {
      transform: rotate(360deg);
    }
  }
  :global(.icon-spin) {
    animation: icon-spin-anim 1s linear infinite;
  }
</style>