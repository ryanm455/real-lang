//! Scalar C stdio calls behind the standard library's recoverable I/O API.
use super::*;

impl FunctionTranslator<'_> {
    fn call_stdio(
        &mut self,
        name: &str,
        arguments: &[Value],
        result: Type,
        span: SimpleSpan,
    ) -> Result<Value, Located<CodegenError>> {
        let mut signature = self.module.make_signature();
        for &argument in arguments {
            signature
                .params
                .push(AbiParam::new(self.builder.func.dfg.value_type(argument)));
        }
        signature.returns.push(AbiParam::new(result));
        let id = self
            .module
            .declare_function(name, Linkage::Import, &signature)
            .map_err(|error| io_error(span, error.to_string()))?;
        let reference = self.module.declare_func_in_func(id, self.builder.func);
        let call = self.builder.ins().call(reference, arguments);
        Ok(self.builder.inst_results(call)[0])
    }

    fn stdin_stream(&mut self, span: SimpleSpan) -> Result<Value, Located<CodegenError>> {
        if cfg!(windows) {
            let index = self.builder.ins().iconst(types::I32, 0);
            return self.call_stdio("__acrt_iob_func", &[index], self.ptr_type, span);
        }
        let name = if cfg!(target_vendor = "apple") {
            "__stdinp"
        } else {
            "stdin"
        };
        let data = self
            .module
            .declare_data(name, Linkage::Import, false, false)
            .map_err(|error| io_error(span, error.to_string()))?;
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
        let byte = self.call_stdio("fgetc", &[stream], types::I32, span)?;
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

        let status = self.call_stdio("ferror", &[stream], types::I32, span)?;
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
            ("Builtin_io_open", [path, mode]) => {
                self.call_stdio("fopen", &[*path, *mode], self.ptr_type, span)
            }
            ("Builtin_io_stdin_byte", []) => {
                let stream = self.stdin_stream(span)?;
                self.read_stdio_byte(stream, span)
            }
            ("Builtin_io_file_byte", [stream]) => self.read_stdio_byte(*stream, span),
            ("Builtin_io_write_byte", [stream, byte]) => {
                let byte = self.builder.ins().uextend(types::I32, *byte);
                let status = self.call_stdio("fputc", &[byte, *stream], types::I32, span)?;
                Ok(self
                    .builder
                    .ins()
                    .icmp_imm(IntCC::SignedGreaterThanOrEqual, status, 0))
            }
            ("Builtin_io_close", [stream]) => {
                let status = self.call_stdio("fclose", &[*stream], types::I32, span)?;
                Ok(self.builder.ins().icmp_imm(IntCC::Equal, status, 0))
            }
            _ => Err(io_error(
                span,
                format!("Unsupported stdio operation {name}"),
            )),
        }
    }
}

fn io_error(span: SimpleSpan, message: String) -> Located<CodegenError> {
    Located::new(CodegenError::UnsupportedOperation { message }, span)
}
