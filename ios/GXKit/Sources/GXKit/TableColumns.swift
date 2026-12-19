/// How wide each column of a Markdown table is drawn, so that its text wraps inside its
/// cell and every row is as tall as its tallest cell.
public enum TableColumns {
    /// The widths for columns whose text, on one line, is `natural` wide. A column is
    /// never wider than `cap`. When `available` is known and the columns would not fit in
    /// it, the narrow columns keep their width and the wide ones share what is left
    /// equally, but none is cut below `floor` (or its own width, if less): a table that
    /// still does not fit is wider than `available` and scrolls.
    public static func widths(natural: [Double], available: Double?, cap: Double = 280, floor: Double = 72) -> [Double] {
        let want = natural.map { min(max($0, 0), cap) }
        guard let available, available > 0, want.reduce(0, +) > available else { return want }
        var out = want
        var open = Array(want.indices)
        var room = available
        while !open.isEmpty {
            let share = room / Double(open.count)
            let fits = open.filter { want[$0] <= share }
            if fits.isEmpty {
                for i in open { out[i] = share }
                break
            }
            for i in fits { room -= want[i] }
            open.removeAll { fits.contains($0) }
        }
        return out.indices.map { max(out[$0], min(want[$0], floor)) }
    }
}
