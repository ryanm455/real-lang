struct Guard: Drop {
    let id: Int;
    fn drop(self: Self) { print("guard \(self.id)"); }
}

struct Ticket: Drop {
    let id: Int;
    fn drop(self: Self) { print("ticket \(self.id)"); }
}

struct InputFailure: Drop {
    let code: Int;
    fn drop(self: Self) { print("input error \(self.code)"); }
}

struct ApiFailure: Drop {
    let code: Int;
    fn drop(self: Self) { print("API error \(self.code)"); }
}

fn acquire(succeeds: Bool) -> Result<Ticket, InputFailure> {
    let guard = new Guard { id: 1 };
    if succeeds {
        ret Result.ok(new Ticket { id: 10 });
    }
    ret Result.err(new InputFailure { code: 20 });
}

fn convert(consuming error: InputFailure) -> ApiFailure {
    let guard = new Guard { id: 2 };
    ret new ApiFailure { code: error.code + 1 };
}

fn load(succeeds: Bool) -> Result<Ticket, ApiFailure> {
    let guard = new Guard { id: 3 };
    ret match acquire(succeeds) {
        ok(ticket) => Result.ok(ticket),
        err(error) => Result.err(convert(error)),
    };
}

fn request(succeeds: Bool) -> Int {
    let guard = new Guard { id: 4 };
    let outcome = load(succeeds);
    ret match consuming outcome {
        ok(ticket) => ticket.id,
        err(error) => error.code,
    };
}

print(request(true));
print(request(false));
