use crate::{AstDecl, Error, Spanned};

pub fn perform_semantic_analysis(ast: &Vec<Spanned<AstDecl>>) -> Result<&Vec<Spanned<AstDecl>>, Vec<Error>> {
    // Perform semantic analysis here

    Ok(ast)
}