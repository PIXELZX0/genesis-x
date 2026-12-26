import { apart } from '../apart'

/** A block of the dashboard anywhere: `<gx-block name="nodes">` in a theme's HTML. */
export const DashboardBlock = apart<{ id: string }>(() => import('./blocks').then((m) => m.Block))
