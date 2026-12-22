//! Buffered and scalar C stdio calls behind the standard library's I/O API.
use super::*;

impl FunctionTranslator<'_> {
    fn emit_ptr_int(&mut self, value: Value) -> Value {
        if self.ptr_type == types::I64 {
            value
        } else {
            self.builder.ins().ireduce(self.ptr_type, value)
        }
    }

    fn emit_i64(&mut self, value: Value) -> Value {
        if self.ptr_type == types::I64 {
            value
        } else {
            self.builder.ins().uextend(types::I64, value)
        }
    }

    fn std_stream(
        &mut self,
        index: i32,
        unix_name: &str,
        apple_name: &str,
        span: SimpleSpan,
    ) -> Result<Value, Diagnostic> {
        if cfg!(windows) {
            let index = self.builder.ins().iconst(types::I32, i64::from(index));
            return self.call_imported_val("__acrt_iob_func", &[index], self.ptr_type, span);
        }
        let name = if cfg!(target_vendor = "apple") {
            apple_name
        } else {
            unix_name
        };
        let data = self
            .module
            .declare_data(name, Linkage::Import, false, false)
            .map_err(module_error(span))?;
        let reference = self.module.declare_data_in_func(data, self.builder.func);
        let slot = self.builder.ins().global_value(self.ptr_type, reference);
        Ok(self.load_ptr(slot, 0))
    }

    fn read_stdio_byte(&mut self, stream: Value, span: SimpleSpan) -> Result<Value, Diagnostic> {
        let byte = self.call_imported_val("fgetc", &[stream], types::I32, span)?;
        let value = self.builder.ins().sextend(types::I64, byte);
        let failed_or_eof = self.builder.ins().icmp_imm(IntCC::SignedLessThan, byte, 0);
        let classify = self.builder.create_block();
        let done = self.builder.create_block();
        self.builder.append_block_param(done, types::I64);
        self.builder
            .ins()
            .brif(failed_or_eof, classify, &[], done, &[value]);
        self.builder.seal_block(classify);
        self.builder.switch_to_block(classify);

        let status = self.call_imported_val("ferror", &[stream], types::I32, span)?;
        let failed = self.builder.ins().icmp_imm(IntCC::NotEqual, status, 0);
        let err = self.builder.ins().iconst(types::I64, -2);
        let eof = self.builder.ins().iconst(types::I64, -1);
        let sentinel = self.builder.ins().select(failed, err, eof);
        self.builder.ins().jump(done, &[sentinel]);
        self.builder.seal_block(done);
        self.builder.switch_to_block(done);
        Ok(self.builder.block_params(done)[0])
    }

    fn write_bytes(
        &mut self,
        stream: Value,
        data: Value,
        len: Value,
        span: SimpleSpan,
    ) -> Result<Value, Diagnostic> {
        let is_empty = self.builder.ins().icmp_imm(IntCC::Equal, len, 0);
        let call_bb = self.builder.create_block();
        let done = self.builder.create_block();
        self.builder.append_block_param(done, types::I8);
        let ok = self.builder.ins().iconst(types::I8, 1);
        self.builder.ins().brif(is_empty, done, &[ok], call_bb, &[]);
        self.builder.seal_block(call_bb);
        self.builder.switch_to_block(call_bb);

        let size = self.builder.ins().iconst(self.ptr_type, 1);
        let count = self.emit_ptr_int(len);
        let written =
            self.call_imported_val("fwrite", &[data, size, count, stream], self.ptr_type, span)?;
        let all_written = self.builder.ins().icmp(IntCC::Equal, written, count);
        self.builder.ins().jump(done, &[all_written]);
        self.builder.seal_block(done);
        self.builder.switch_to_block(done);
        Ok(self.builder.block_params(done)[0])
    }

    fn read_stdio_at(
        &mut self,
        stream: Value,
        buf: Value,
        offset: Value,
        cap: Value,
        span: SimpleSpan,
    ) -> Result<Value, Diagnostic> {
        let offset = self.emit_ptr_int(offset);
        let dest = self.builder.ins().iadd(buf, offset);
        let size = self.builder.ins().iconst(self.ptr_type, 1);
        let count = self.emit_ptr_int(cap);
        let read =
            self.call_imported_val("fread", &[dest, size, count, stream], self.ptr_type, span)?;
        let read_i64 = self.emit_i64(read);
        let got_bytes = self.builder.ins().icmp_imm(IntCC::NotEqual, read, 0);
        let check_err = self.builder.create_block();
        let done = self.builder.create_block();
        self.builder.append_block_param(done, types::I64);
        self.builder
            .ins()
            .brif(got_bytes, done, &[read_i64], check_err, &[]);
        self.builder.seal_block(check_err);
        self.builder.switch_to_block(check_err);

        let status = self.call_imported_val("ferror", &[stream], types::I32, span)?;
        let failed = self.builder.ins().icmp_imm(IntCC::NotEqual, status, 0);
        let err = self.builder.ins().iconst(types::I64, -1);
        let eof = self.builder.ins().iconst(types::I64, 0);
        let sentinel = self.builder.ins().select(failed, err, eof);
        self.builder.ins().jump(done, &[sentinel]);
        self.builder.seal_block(done);
        self.builder.switch_to_block(done);
        Ok(self.builder.block_params(done)[0])
    }

    pub(super) fn io_builtin(
        &mut self,
        name: &str,
        arguments: &[Value],
        span: SimpleSpan,
    ) -> Result<Value, Diagnostic> {
        match (name, arguments) {
            ("Builtin_io_null", []) => Ok(self.null()),
            ("Builtin_io_is_null", [stream]) => {
                Ok(self.builder.ins().icmp_imm(IntCC::Equal, *stream, 0))
            }
            ("Builtin_io_open", [path, mode]) => {
                self.call_imported_val("fopen", &[*path, *mode], self.ptr_type, span)
            }
            ("Builtin_io_stdin_byte", []) => {
                let stream = self.std_stream(0, "stdin", "__stdinp", span)?;
                self.read_stdio_byte(stream, span)
            }
            ("Builtin_io_write_bytes", [stream, data, len]) => {
                self.write_bytes(*stream, *data, *len, span)
            }
            ("Builtin_io_write_stdout", [data, len]) => {
                let stream = self.std_stream(1, "stdout", "__stdoutp", span)?;
                self.write_bytes(stream, *data, *len, span)
            }
            ("Builtin_io_read_at", [stream, buf, offset, cap]) => {
                self.read_stdio_at(*stream, *buf, *offset, *cap, span)
            }
            ("Builtin_io_close", [stream]) => {
                let status = self.call_imported_val("fclose", &[*stream], types::I32, span)?;
                Ok(self.builder.ins().icmp_imm(IntCC::Equal, status, 0))
            }
            _ => Err(unsupported(
                span,
                format!("Unsupported stdio operation {name}"),
            )),
        }
    }
}
