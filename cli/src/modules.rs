use std::{
    collections::{HashMap, hash_map::Entry},
    fs,
    path::{Path, PathBuf},
};

use ariadne::{Label, Source};
use errors::{FileId, IntoDiagnosticReport, SimpleSpan, error_report};
use symbols::interner::Symbol;
use syntax::{
    SourceOrigin,
    ast::{Import, SourceUnit, Stmt, StmtKind},
    modules::{Names, declaration, resolve_names},
    parse_unit,
    type_provider::TypeStorage,
};

use crate::{
    Diagnostics, LEXICAL, ReportTy, SourceMap,
    api_docs::ApiDocs,
    packages::{self, Project},
};

type ImportError = Box<ReportTy>;
type Exports = HashMap<Symbol, (Symbol, bool)>;

struct ModuleFile {
    module: String,
    path: PathBuf,
    package: Option<String>,
}

pub(super) struct ParsedProgram {
    pub statements: Vec<Stmt>,
    pub types: TypeStorage,
    pub sources: SourceMap,
    pub documentation: Option<ApiDocs>,
}

pub(super) fn load(
    path: &Path,
    display: &'static str,
    types: TypeStorage,
    sources: SourceMap,
    verbose: bool,
    project: Option<&Project>,
    document: bool,
) -> Result<ParsedProgram, Diagnostics> {
    let mut loader = Loader {
        root: PathBuf::new(),
        types,
        sources,
        verbose,
        stack: Vec::new(),
        loaded: HashMap::new(),
        statements: Vec::new(),
        project,
        next_module: 0,
        documentation: document.then(ApiDocs::default),
    };
    if let Err(report) = loader.entry(path, display) {
        return Err((vec![*report], loader.sources));
    }
    Ok(ParsedProgram {
        statements: loader.statements,
        types: loader.types,
        sources: loader.sources,
        documentation: loader.documentation,
    })
}

struct Loader<'project> {
    root: PathBuf,
    project: Option<&'project Project>,
    next_module: usize,
    documentation: Option<ApiDocs>,
    types: TypeStorage,
    sources: SourceMap,
    verbose: bool,
    stack: Vec<PathBuf>,
    loaded: HashMap<PathBuf, Exports>,
    statements: Vec<Stmt>,
}

fn report(span: SimpleSpan, message: impl Into<String>) -> ImportError {
    let message = message.into();
    let builder = error_report(span).with_message(&message);
    let builder = if span.start == span.end {
        builder
    } else {
        builder.with_label(Label::new(span).with_message(message))
    };
    Box::new(builder.finish())
}

impl Loader<'_> {
    fn document(&mut self, module: Option<&str>, package: Option<&str>, unit: &SourceUnit) {
        if let Some(docs) = &mut self.documentation
            && self
                .project
                .is_none_or(|project| package == Some(project.root_name.as_str()))
        {
            docs.record(module, &unit.statements, &self.types);
        }
    }

    fn read_file(
        &mut self,
        path: &Path,
        display: &'static str,
        origin: SimpleSpan,
    ) -> Result<SourceUnit, ImportError> {
        let source = fs::read_to_string(path).map_err(|err| {
            self.sources
                .entry(display.into())
                .or_insert_with(|| Source::from(String::new()));
            report(origin, format!("Cannot read {display}: {err}"))
        })?;
        if self.verbose {
            println!("{} Parsing {display}", LEXICAL);
        }
        self.sources
            .insert(display.to_owned(), Source::from(source.clone()));
        let types = std::mem::take(&mut self.types);
        let (unit, types) = parse_unit(display, &source, types, SourceOrigin::User)
            .map_err(|err| Box::new(err.to_diagnostic_report()))?;
        self.types = types;
        Ok(unit)
    }

    fn entry(&mut self, path: &Path, display: &'static str) -> Result<(), ImportError> {
        let span = SimpleSpan::dummy(FileId::new(display));
        let mut unit = self.read_file(path, display, span)?;
        let package = self.project.map(|project| project.root_name.as_str());
        self.document(None, package, &unit);
        if !unit.imports.is_empty() {
            let canonical = path
                .canonicalize()
                .map_err(|err| report(span, format!("Cannot resolve {display}: {err}")))?;
            // The project root is the real entry file's containing directory,
            // not the working directory or each importing file's directory.
            self.root = canonical.parent().unwrap().to_path_buf();
            self.stack.push(canonical);
            let mut declared = Names::new();
            for stmt in &unit.statements {
                if let Some((symbol, _)) = declaration(stmt) {
                    declared.insert(symbol, symbol);
                }
                if let StmtKind::ExternBlock(prototypes) = &stmt.kind {
                    for p in prototypes {
                        if let Some((symbol, _)) = declaration(p) {
                            declared.insert(symbol, symbol);
                        }
                    }
                }
            }
            let names = self.include_imports(&unit.imports, &declared, package)?;
            resolve_names(&mut unit.statements, &declared, &names, &mut self.types);
            self.stack.pop();
        }
        self.statements.extend(unit.statements);
        Ok(())
    }

    fn include_imports(
        &mut self,
        imports: &[Import],
        declared: &Names,
        package: Option<&str>,
    ) -> Result<Names, ImportError> {
        let mut visible = declared.clone();
        for import in imports {
            if import.names.is_empty() {
                return Err(report(import.span, "An import must list at least one name"));
            }
            let found = self.discover(import, package)?;
            let ModuleFile {
                module,
                path,
                package,
            } = found;
            self.read_module(&module, &path, import.span, package.as_deref())?;
            let exports = &self.loaded[&path];
            for &name in &import.names {
                let Some(&(resolved, public)) = exports.get(&name) else {
                    return Err(report(
                        import.span,
                        format!("Module {module} does not declare {name}"),
                    ));
                };
                if !public {
                    return Err(report(
                        import.span,
                        format!("{name} is private in module {module}"),
                    ));
                }
                match visible.entry(name) {
                    Entry::Occupied(_) => {
                        return Err(report(
                            import.span,
                            format!("Duplicate name {name} in import"),
                        ));
                    }
                    Entry::Vacant(binding) => {
                        binding.insert(resolved);
                    }
                }
            }
        }
        Ok(visible)
    }

    fn discover(
        &self,
        import: &Import,
        source_package: Option<&str>,
    ) -> Result<ModuleFile, ImportError> {
        let pieces = import
            .path
            .iter()
            .map(|name| name.as_str())
            .collect::<Vec<_>>();
        let name = pieces.join("::");
        let (package, file) = if let Some((project, source)) = self.project.zip(source_package) {
            let (name, file) = project.resolve_import(source, &pieces);
            (Some(name), file)
        } else {
            (None, packages::source_file(&self.root, &pieces))
        };
        let canonical = file.canonicalize().map_err(|err| {
            report(
                import.span,
                format!("Cannot find module {name} ({}): {err}", file.display()),
            )
        })?;
        let allowed = if let Some((project, target)) = self.project.zip(package.as_deref()) {
            project.permits_source(target, &canonical)
        } else {
            canonical.starts_with(&self.root)
        };
        if !allowed {
            return Err(report(
                import.span,
                format!("Module {name} resolves outside the project root"),
            ));
        }
        if let Some(start) = self.stack.iter().position(|active| active == &canonical) {
            let cycle = self.stack[start..]
                .iter()
                .chain([&canonical])
                .map(|p| {
                    p.strip_prefix(&self.root)
                        .unwrap_or(p)
                        .display()
                        .to_string()
                })
                .collect::<Vec<_>>();
            return Err(report(
                import.span,
                format!("Cyclic module import: {}", cycle.join(" -> ")),
            ));
        }
        Ok(ModuleFile {
            module: name,
            path: canonical,
            package,
        })
    }

    fn read_module(
        &mut self,
        module: &str,
        path: &Path,
        imported_at: SimpleSpan,
        package: Option<&str>,
    ) -> Result<(), ImportError> {
        if self.loaded.contains_key(path) {
            return Ok(());
        }
        let display = Box::leak(path.display().to_string().into_boxed_str());
        self.stack.push(path.to_path_buf());
        let module_id = self.next_module;
        self.next_module += 1;
        let mut unit = self.read_file(path, display, imported_at)?;
        self.document(Some(module), package, &unit);
        let mut local = Names::new();
        let mut exports = Exports::new();
        for statement in &unit.statements {
            let permitted = match &statement.kind {
                StmtKind::Fn(f) => !f.borrow().prototype.is_extern,
                StmtKind::Struct(_) | StmtKind::Protocol(_) | StmtKind::Type(..) => true,
                _ => false,
            };
            if !permitted {
                return Err(report(
                    statement.span,
                    "Imported modules may contain functions with bodies, types, and protocols, not executable statements or extern declarations",
                ));
            }
            let (name, public) = declaration(statement).unwrap();
            // '$' is not an identifier character. The separator cannot occur
            // in a source name, so distinct module/name pairs stay distinct.
            let identity = if package.is_some() {
                format!("$package_module${module_id}${name}")
            } else {
                format!("$module${module}${name}")
            };
            let resolved = Symbol::intern(&identity);
            if local.insert(name, resolved).is_some() {
                return Err(report(
                    statement.span,
                    format!("Duplicate name {name} in module {module}"),
                ));
            }
            exports.insert(name, (resolved, public));
        }
        let visible = self.include_imports(&unit.imports, &local, package)?;
        resolve_names(&mut unit.statements, &local, &visible, &mut self.types);
        self.statements.extend(unit.statements);
        self.loaded.insert(path.to_path_buf(), exports);
        self.stack.pop();
        Ok(())
    }
}
