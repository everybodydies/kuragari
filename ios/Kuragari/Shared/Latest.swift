/// Reads what the Rust side has loaded off the main thread, which a long list
/// would hold up. Asked again while it reads, it reads once more, and
/// everyone who waits gets that.
final class Latest<Value: Sendable> {
    private var isStale = false
    private var reading: Task<Value, Never>?

    var isReading: Bool { reading != nil }

    /// `ask` is made anew for each time it reads, with what is wanted by then.
    func read(_ ask: @escaping () -> @Sendable () -> Value) async -> Value {
        isStale = true
        if let reading { return await reading.value }
        let task = Task {
            var new: Value
            repeat {
                isStale = false
                let work = ask()
                new = await Task.detached { work() }.value
            } while isStale
            reading = nil
            return new
        }
        reading = task
        return await task.value
    }
}
