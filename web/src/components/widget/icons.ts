/**
 * The icons a widget layout may name (widgets.rs ICONS) and the lucide icon each is drawn
 * with here. The Apple apps map the same names to SF Symbols (ios/Shared/Widgets/WidgetIcons.swift).
 */
import {
  AlarmClock, ArrowDown, ArrowRight, ArrowUp, Battery, Bell, Bike, Bitcoin, BookOpen, Bookmark, Bot, Briefcase, Building2, Calendar, Camera, Car,
  ChartColumn, ChartLine, Check, CircleCheck, CircleDollarSign, CircleX, Clock, Cloud, CloudLightning, CloudRain, CloudSun, Code, Coffee, Cpu,
  CreditCard, Droplet, Dumbbell, Film, Flag, Flame, Footprints, Gamepad2, Gift, GitBranch, Globe, GraduationCap, Heart, House, Image, Inbox, Info,
  Key, Leaf, List, ListChecks, Lock, Mail, Map, MapPin, MessageCircle, Moon, Music, Newspaper, Package, Pause, Pencil, Phone, Plane, Play,
  Rocket, Server, Shield, ShoppingCart, Snowflake, Sparkles, Star, Sun, Target, Terminal, Thermometer, Timer, TrainFront, TrendingDown,
  TrendingUp, TriangleAlert, Trophy, Umbrella, User, Users, Utensils, Wifi, Wind, Zap, type LucideIcon,
} from 'lucide-react'

export const ICONS: Record<string, LucideIcon> = {
  sun: Sun, moon: Moon, cloud: Cloud, cloud_sun: CloudSun, rain: CloudRain, snow: Snowflake, storm: CloudLightning, wind: Wind,
  thermometer: Thermometer, drop: Droplet, umbrella: Umbrella, calendar: Calendar, clock: Clock, timer: Timer, alarm: AlarmClock, bell: Bell,
  check: Check, check_circle: CircleCheck, x_circle: CircleX, alert: TriangleAlert, info: Info, star: Star, heart: Heart, flag: Flag,
  bookmark: Bookmark, trend_up: TrendingUp, trend_down: TrendingDown, arrow_up: ArrowUp, arrow_down: ArrowDown, arrow_right: ArrowRight,
  chart: ChartLine, bars: ChartColumn, dollar: CircleDollarSign, bitcoin: Bitcoin, cart: ShoppingCart, card: CreditCard, mail: Mail,
  message: MessageCircle, phone: Phone, user: User, users: Users, home: House, building: Building2, map: Map, pin: MapPin, car: Car,
  plane: Plane, train: TrainFront, bike: Bike, walk: Footprints, server: Server, cpu: Cpu, terminal: Terminal, code: Code, git: GitBranch,
  globe: Globe, wifi: Wifi, battery: Battery, bolt: Zap, lock: Lock, key: Key, shield: Shield, music: Music, play: Play, pause: Pause,
  book: BookOpen, news: Newspaper, coffee: Coffee, food: Utensils, dumbbell: Dumbbell, flame: Flame, leaf: Leaf, gift: Gift,
  sparkles: Sparkles, list: List, checklist: ListChecks, package: Package, bot: Bot, inbox: Inbox, pencil: Pencil, camera: Camera,
  image: Image, film: Film, gamepad: Gamepad2, trophy: Trophy, graduation: GraduationCap, briefcase: Briefcase, zap: Zap, rocket: Rocket,
  target: Target,
}
