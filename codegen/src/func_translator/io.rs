//! Scalar C stdio calls behind the standard library's recoverable I/O API.
use super::*;

impl FunctionTranslator<'_> {
    fn stdin_stream(&mut self, span: SimpleSpan) -> Result<Value, Located<CodegenError>> {
        if cfg!(windows) {
            let index = self.builder.ins().iconst(types::I32, 0);
            return Ok(self
                .call_imported("__acrt_iob_func", &[index], Some(self.ptr_type), span)?
                .unwrap());
        }
        let name = if cfg!(target_vendor = "apple") {
            "__stdinp"
        } else {
            "stdin"
        };
        let data = self
            .module
            .declare_data(name, Linkage::Import, false, false)
            .map_err(module_error(span))?;
        let reference = self.module.declare_data_in_func(data, self.builder.func);
        let slot = self.builder.ins().global_value(self.ptr_type, reference);
        Ok(self
            .builder
            .ins()
            .load(self.ptr_type, MemFlags::new(), slot, 0))
    }

    fn read_stdio_byte(
        &mut self,
        stream: Value,
        span: SimpleSpan,
    ) -> Result<Value, Located<CodegenError>> {
        let byte = self
            .call_imported("fgetc", &[stream], Some(types::I32), span)?
            .unwrap();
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

        let status = self
            .call_imported("ferror", &[stream], Some(types::I32), span)?
            .unwrap();
        let failed = self.builder.ins().icmp_imm(IntCC::NotEqual, status, 0);
        let err = self.builder.ins().iconst(types::I64, -2);
        let eof = self.builder.ins().iconst(types::I64, -1);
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
    ) -> Result<Value, Located<CodegenError>> {
        match (name, arguments) {
            ("Builtin_io_null", []) => Ok(self.null()),
            ("Builtin_io_is_null", [stream]) => {
                Ok(self.builder.ins().icmp_imm(IntCC::Equal, *stream, 0))
            }
            ("Builtin_io_open", [path, mode]) => Ok(self
                .call_imported("fopen", &[*path, *mode], Some(self.ptr_type), span)?
                .unwrap()),
            ("Builtin_io_stdin_byte", []) => {
                let stream = self.stdin_stream(span)?;
                self.read_stdio_byte(stream, span)
            }
            ("Builtin_io_file_byte", [stream]) => self.read_stdio_byte(*stream, span),
            ("Builtin_io_write_byte", [stream, byte]) => {
                let byte = self.builder.ins().uextend(types::I32, *byte);
                let status = self
                    .call_imported("fputc", &[byte, *stream], Some(types::I32), span)?
                    .unwrap();
                Ok(self
                    .builder
                    .ins()
                    .icmp_imm(IntCC::SignedGreaterThanOrEqual, status, 0))
            }
            ("Builtin_io_close", [stream]) => {
                let status = self
                    .call_imported("fclose", &[*stream], Some(types::I32), span)?
                    .unwrap();
                Ok(self.builder.ins().icmp_imm(IntCC::Equal, status, 0))
            }
            _ => Err(unsupported(
                span,
                format!("Unsupported stdio operation {name}"),
            )),
        }
    }
}
