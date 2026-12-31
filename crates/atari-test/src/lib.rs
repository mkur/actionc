//! Test registration shared by the compiler and Atari VM test crates.
//! Ordinary builds keep the original test paths and runtime order.
use proc_macro::{Ident, TokenStream, TokenTree};

/// Register an ordinary test. Only the opt-in suite adds a libtest filter
/// prefix. The test must use a standalone runtime or a filtered matrix.
#[proc_macro_attribute]
pub fn case(args: TokenStream, item: TokenStream) -> TokenStream {
    assert!(args.is_empty(), "case takes no arguments");
    let mut test: TokenStream = "#[test]".parse().unwrap();
    if !cfg!(feature = "standalone") {
        test.extend(item);
        return test;
    }
    let mut tokens = item.into_iter();
    for token in tokens.by_ref() {
        let is_fn = matches!(&token, TokenTree::Ident(id) if id.to_string() == "fn");
        test.extend([token]);
        if is_fn {
            let Some(TokenTree::Ident(name)) = tokens.next() else {
                panic!("expected a test function name");
            };
            let name = Ident::new(&format!("standalone_suite_{name}"), name.span());
            test.extend([TokenTree::Ident(name)]);
            test.extend(tokens);
            return test;
        }
    }
    panic!("expected a test function");
}

/// Supply the runtime type path used by the calling test crate.
#[proc_macro]
pub fn runtimes(path: TokenStream) -> TokenStream {
    let source = if cfg!(feature = "standalone") {
        format!("[{path}::Standalone]")
    } else {
        format!("[{path}::ActionCart, {path}::Standalone]")
    };
    source.parse().unwrap()
}

/// For matrices with additional per-runtime inputs and expectations.
#[proc_macro]
pub fn standalone_only(args: TokenStream) -> TokenStream {
    assert!(args.is_empty(), "standalone_only takes no arguments");
    cfg!(feature = "standalone").to_string().parse().unwrap()
}
