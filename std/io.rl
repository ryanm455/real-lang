enum IOError {
    case invalidPath;
    case openFailed;
    case closed;
    case wrongMode;
    case readFailed;
    case writeFailed;
    case closeFailed;
    case invalidUtf8;
}

struct FileClosed {}

struct File: Drop {
    let mut handle: Builtin.RawPointer;
    let writable: Bool;

    pub static fn openRead(path: String) -> Result<File, IOError> {
        ret Builtin_openTextFile(path, false);
    }

    pub static fn openWrite(path: String) -> Result<File, IOError> {
        ret Builtin_openTextFile(path, true);
    }

    pub fn readText(mut self: Self) -> Result<String, IOError> {
        if Builtin_fileIsNull(self.handle) { ret Result.err(IOError.closed()); }
        if self.writable { ret Result.err(IOError.wrongMode()); }
        let mut data: Array<Builtin.UInt8> = [];
        while true {
            if data.count == data.reserved {
                let mut next = data.reserved * 2;
                if next < data.count + 4096 { next = data.count + 4096; }
                data.reserve(next);
            }
            let avail = data.reserved - data.count;
            let n = new Int { value: Builtin.io_read_at(self.handle, data.storage, data.count.value, avail.value) };
            if n < 0 { ret Result.err(IOError.readFailed()); }
            if n == 0 { break; }
            data.count = data.count + n;
        }
        if !Builtin_validInputUtf8(data) { ret Result.err(IOError.invalidUtf8()); }
        ret Result.ok(new String { bytes: data });
    }

    pub fn writeText(mut self: Self, text: String) -> Result<Int, IOError> {
        if Builtin_fileIsNull(self.handle) { ret Result.err(IOError.closed()); }
        if !self.writable { ret Result.err(IOError.wrongMode()); }
        let written = new Bool { value: Builtin.io_write_bytes(self.handle, text.bytes.storage, text.len().value) };
        if !written { ret Result.err(IOError.writeFailed()); }
        ret Result.ok(text.len());
    }

    pub fn close(mut self: Self) -> Result<FileClosed, IOError> {
        if Builtin_fileIsNull(self.handle) { ret Result.err(IOError.closed()); }
        let handle = self.handle;
        // The C stream ceases to be owned even if flushing on close fails.
        self.handle = Builtin.io_null();
        let closed = new Bool { value: Builtin.io_close(handle) };
        if !closed { ret Result.err(IOError.closeFailed()); }
        ret Result.ok(new FileClosed {});
    }

    fn drop(self: Self) {
        if !Builtin_fileIsNull(self.handle) { Builtin.io_close(self.handle); }
    }
}

// Raw byte values are 0..255, with -1 for clean EOF and -2 for an I/O error.
fn readLine() -> Result<String?, IOError> {
    let mut data: Array<Builtin.UInt8> = [];
    let mut stoppedAtNewline = false;
    while true {
        let raw = Builtin.io_stdin_byte();
        let byte = new Int { value: raw };
        if byte == -2 { ret Result.err(IOError.readFailed()); }
        if byte == -1 { break; }
        if byte == 10 {
            stoppedAtNewline = true;
            break;
        }
        data.append(Builtin.int_to_byte(raw));
    }
    if data.len() == 0 && !stoppedAtNewline { ret Result.ok(Optional.none()); }
    if stoppedAtNewline && data.len() > 0 {
        let last = new Int { value: Builtin.byte_to_int(data[data.len() - 1]) };
        if last == 13 { data.count = data.count - 1; }
    }
    if !Builtin_validInputUtf8(data) { ret Result.err(IOError.invalidUtf8()); }
    ret Result.ok(Optional.some(new String { bytes: data }));
}

fn Builtin_fileIsNull(handle: Builtin.RawPointer) -> Bool {
    ret new Bool { value: Builtin.io_is_null(handle) };
}

fn Builtin_openTextFile(path: String, writable: Bool) -> Result<File, IOError> {
    let mut index = 0;
    while index < path.len() {
        if path.byte(index) == 0 { ret Result.err(IOError.invalidPath()); }
        index = index + 1;
    }
    let mut filename = path.bytes;
    filename.append(Builtin.int_to_byte(0));
    let mode = if writable { "wb" } else { "rb" };
    let mut modeBytes = mode.bytes;
    modeBytes.append(Builtin.int_to_byte(0));
    let handle = Builtin.io_open(filename.storage, modeBytes.storage);
    if Builtin_fileIsNull(handle) { ret Result.err(IOError.openFailed()); }
    ret Result.ok(new File {handle: handle, writable: writable});
}

fn Builtin_validInputUtf8(data: Array<Builtin.UInt8>) -> Bool {
    let mut index = 0;
    while index < data.len() {
        let lead = new Int { value: Builtin.byte_to_int(data[index]) };
        if lead >= 128 {
            if lead < 194 || lead > 244 { ret false; }
            let width = if lead < 224 { 2 } else { if lead < 240 { 3 } else { 4 } };
            if data.len() - index < width { ret false; }
            let second = new Int { value: Builtin.byte_to_int(data[index + 1]) };
            // Reject overlong values, surrogate code points, and values past U+10FFFF.
            if lead == 224 && second < 160 || lead == 237 && second > 159
                || lead == 240 && second < 144 || lead == 244 && second > 143
            {
                ret false;
            }
            let mut offset = 1;
            while offset < width {
                let continuation = new Int { value: Builtin.byte_to_int(data[index + offset]) };
                if continuation < 128 || continuation > 191 { ret false; }
                offset = offset + 1;
            }
            index = index + width;
        } else {
            index = index + 1;
        }
    }
    ret true;
}
