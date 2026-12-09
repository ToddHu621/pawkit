macro_rules! paren_delimited (
    ($i:expr, $submac:ident!( $($args:tt)* )) => ({
        delimited!($i, char!('('), $submac!($($args)*), char!(')'))
    });
    ($i:expr, $f:expr) => (
        paren_delimited!($i, call!($f))
    );
);

macro_rules! parenthesized_list (
    ($i:expr, $submac:ident!( $($args:tt)* )) => ({
        paren_delimited!($i, separated_list!(char!(' '), $submac!($($args)*)))
    });
    ($i:expr, $f:expr) => (
        parenthesized_list!($i, call!($f))
    );
);

macro_rules! parenthesized_nonempty_list (
    ($i:expr, $submac:ident!( $($args:tt)* )) => ({
        paren_delimited!($i, separated_nonempty_list!(char!(' '), $submac!($($args)*)))
    });
    ($i:expr, $f:expr) => (
        parenthesized_nonempty_list!($i, call!($f))
    );
);

macro_rules! opt_opt(
    ($i:expr, $submac:ident!( $($args:tt)* )) => ({
        use nom::lib::std::result::Result::*;
        use nom::lib::std::option::Option::*;
        use nom::Err;

        let i_ = $i.clone();
        match $submac!(i_, $($args)*) {
            Ok((i,o))          => Ok((i, o)),
            Err(Err::Error(_)) => Ok(($i, None)),
            Err(e)             => Err(e),
        }
    });
    ($i:expr, $f:expr) => (
        opt_opt!($i, call!($f))
    );
);

// Local semicolon-free overrides of nom 5's `alt!` and `do_parse!` macros.
// nom 5.1.3 emits trailing semicolons in expression position inside recursive arms,
// which triggers Rust's future-incompatibility lint `semicolon_in_expressions_from_non_local_macros`
// (rust-lang/rust#79813). Removing those stray semicolons eliminates all 196 warnings.
macro_rules! alt (
    (__impl $i:expr, $submac:ident!( $($args:tt)* ), $($rest:tt)* ) => (
        compile_error!("alt uses '|' as separator, not ','")
    );
    (__impl $i:expr, $e:path, $($rest:tt)* ) => (
        alt!(__impl $i, call!($e) , $($rest)*)
    );
    (__impl $i:expr, $e:path | $($rest:tt)*) => (
        alt!(__impl $i, call!($e) | $($rest)*)
    );
    (__impl $i:expr, $subrule:ident!( $($args:tt)*) | $($rest:tt)*) => (
        {
            use nom::lib::std::result::Result::*;
            use nom::Err;

            let i_ = $i.clone();
            let res = $subrule!(i_, $($args)*);
            match res {
                Ok(o) => Ok(o),
                Err(Err::Error(e)) => {
                    let out = alt!(__impl $i, $($rest)*);
                    #[allow(dead_code)]
                    fn unify_types<T>(_: &T, _: &T) {}
                    if let Err(Err::Error(ref e2)) = out {
                        unify_types(&e, e2);
                    }
                    out
                },
                Err(e) => Err(e),
            }
        }
    );
    (__impl $i:expr, $subrule:ident!( $($args:tt)* ) => { $gen:expr } | $($rest:tt)*) => (
        {
            use nom::lib::std::result::Result::*;
            use nom::Err;

            let i_ = $i.clone();
            match $subrule!(i_, $($args)* ) {
                Ok((i, o)) => Ok((i, $gen(o))),
                Err(Err::Error(e)) => {
                    let out = alt!(__impl $i, $($rest)*);
                    #[allow(dead_code)]
                    fn unify_types<T>(_: &T, _: &T) {}
                    if let Err(Err::Error(ref e2)) = out {
                        unify_types(&e, e2);
                    }
                    out
                },
                Err(e) => Err(e),
            }
        }
    );
    (__impl $i:expr, $e:path => { $gen:expr } | $($rest:tt)*) => (
        alt!(__impl $i, call!($e) => { $gen } | $($rest)*)
    );
    (__impl $i:expr, __end) => (
        {
            use nom::{Err, error::ErrorKind};
            let e2 = ErrorKind::Alt;
            let err = Err::Error(nom::error_position!($i, e2));
            Err(err)
        }
    );
    ($i:expr, $($rest:tt)*) => (
        {
            alt!(__impl $i, $($rest)* | __end)
        }
    );
);

macro_rules! do_parse (
    (__impl $i:expr, ( $($rest:expr),* )) => (
        nom::lib::std::result::Result::Ok(($i, ( $($rest),* )))
    );
    (__impl $i:expr, $field:ident : $submac:ident!( $($args:tt)* ) ) => (
        do_parse!(__impl $i, $submac!( $($args)* ))
    );
    (__impl $i:expr, $submac:ident!( $($args:tt)* ) ) => (
        compile_error!("do_parse is missing the return value")
    );
    (__impl $i:expr, $field:ident : $submac:ident!( $($args:tt)* ) ~ $($rest:tt)* ) => (
        compile_error!("do_parse uses >> as separator, not ~")
    );
    (__impl $i:expr, $submac:ident!( $($args:tt)* ) ~ $($rest:tt)* ) => (
        compile_error!("do_parse uses >> as separator, not ~")
    );
    (__impl $i:expr, $field:ident : $e:ident ~ $($rest:tt)*) => (
        do_parse!(__impl $i, $field: call!($e) ~ $($rest)*)
    );
    (__impl $i:expr, $e:ident ~ $($rest:tt)*) => (
        do_parse!(__impl $i, call!($e) ~ $($rest)*)
    );
    (__impl $i:expr, $e:ident >> $($rest:tt)*) => (
        do_parse!(__impl $i, call!($e) >> $($rest)*)
    );
    (__impl $i:expr, $submac:ident!( $($args:tt)* ) >> $($rest:tt)*) => (
        {
            use nom::lib::std::result::Result::*;

            let i_ = $i.clone();
            match $submac!(i_, $($args)*) {
                Err(e) => Err(e),
                Ok((i, _)) => {
                    let i_ = i.clone();
                    do_parse!(__impl i_, $($rest)*)
                },
            }
        }
    );
    (__impl $i:expr, $field:ident : $e:ident >> $($rest:tt)*) => (
        do_parse!(__impl $i, $field: call!($e) >> $($rest)*)
    );
    (__impl $i:expr, $field:ident : $submac:ident!( $($args:tt)* ) >> $($rest:tt)*) => (
        {
            use nom::lib::std::result::Result::*;

            let i_ = $i.clone();
            match $submac!(i_, $($args)*) {
                Err(e) => Err(e),
                Ok((i, o)) => {
                    let $field = o;
                    let i_ = i.clone();
                    do_parse!(__impl i_, $($rest)*)
                },
            }
        }
    );
    (__impl $i:expr, $e:ident >> ( $($rest:tt)* )) => (
        do_parse!(__impl $i, call!($e) >> ( $($rest)* ))
    );
    (__impl $i:expr, $submac:ident!( $($args:tt)* ) >> ( $($rest:tt)* )) => ({
        use nom::lib::std::result::Result::*;

        match $submac!($i, $($args)*) {
            Err(e) => Err(e),
            Ok((i, _)) => {
                do_parse!(__finalize i, $($rest)*)
            },
        }
    });
    (__impl $i:expr, $field:ident : $e:ident >> ( $($rest:tt)* )) => (
        do_parse!(__impl $i, $field: call!($e) >> ( $($rest)* ))
    );
    (__impl $i:expr, $field:ident : $submac:ident!( $($args:tt)* ) >> ( $($rest:tt)* )) => ({
        use nom::lib::std::result::Result::*;

        match $submac!($i, $($args)*) {
            Err(e) => Err(e),
            Ok((i, o)) => {
                let $field = o;
                do_parse!(__finalize i, $($rest)*)
            },
        }
    });
    (__finalize $i:expr, ( $o: expr )) => ({
        use nom::lib::std::result::Result::Ok;
        Ok(($i, $o))
    });
    (__finalize $i:expr, ( $($rest:tt)* )) => ({
        use nom::lib::std::result::Result::Ok;
        Ok(($i, ( $($rest)* )))
    });
    ($i:expr, $($rest:tt)*) => (
        {
            do_parse!(__impl $i, $($rest)*)
        }
    );
    ($submac:ident!( $($args:tt)* ) >> $($rest:tt)* ) => (
        compile_error!("do_parse outside named! requires input as first argument")
    );
    ($e:ident! >> $($rest:tt)* ) => (
        do_parse!( call!($e) >> $($rest)*)
    );
);

macro_rules! map (
    (__impl $i:expr, $submac:ident!( $($args:tt)* ), $g:expr) => (
        nom::combinator::mapc($i, move |i| {$submac!(i, $($args)*)}, $g)
    );
    ($i:expr, $submac:ident!( $($args:tt)* ), $g:expr) => (
        map!(__impl $i, $submac!($($args)*), $g)
    );
    ($i:expr, $f:expr, $g:expr) => (
        map!(__impl $i, call!($f), $g)
    );
);

macro_rules! map_res (
    (__impl $i:expr, $submac:ident!( $($args:tt)* ), $submac2:ident!( $($args2:tt)* )) => (
        nom::combinator::map_resc($i, move |i| {$submac!(i, $($args)*)}, move |i| {$submac2!(i, $($args2)*)})
    );
    ($i:expr, $submac:ident!( $($args:tt)* ), $g:expr) => (
        map_res!(__impl $i, $submac!($($args)*), call!($g))
    );
    ($i:expr, $submac:ident!( $($args:tt)* ), $submac2:ident!( $($args2:tt)* )) => (
        map_res!(__impl $i, $submac!($($args)*), $submac2!($($args2)*))
    );
    ($i:expr, $f:expr, $g:expr) => (
        map_res!(__impl $i, call!($f), call!($g))
    );
    ($i:expr, $f:expr, $submac:ident!( $($args:tt)* )) => (
        map_res!(__impl $i, call!($f), $submac!($($args)*))
    );
);

macro_rules! preceded (
    ($i:expr, $submac:ident!( $($args:tt)* ), $submac2:ident!( $($args2:tt)* )) => (
        preceded!($i, |i| $submac!(i, $($args)*), |i| $submac2!(i, $($args2)*))
    );
    ($i:expr, $submac:ident!( $($args:tt)* ), $g:expr) => (
        preceded!($i, |i| $submac!(i, $($args)*), $g)
    );
    ($i:expr, $f:expr, $submac:ident!( $($args:tt)* )) => (
        preceded!($i, $f, |i| $submac!(i, $($args)*))
    );
    ($i:expr, $f:expr, $g:expr) => (
        nom::sequence::precededc($i, $f, $g)
    );
);

macro_rules! flat_map (
    ($i:expr, $submac:ident!( $($args:tt)* ), $submac2:ident!( $($args2:tt)* )) => (
        flat_map!(__impl $i, $submac!($($args)*), $submac2!($($args2)*))
    );
    ($i:expr, $submac:ident!( $($args:tt)* ), $g:expr) => (
        flat_map!(__impl $i, $submac!($($args)*), call!($g))
    );
    ($i:expr, $f:expr, $submac:ident!( $($args:tt)* )) => (
        flat_map!(__impl $i, call!($f), $submac!($($args)*))
    );
    ($i:expr, $f:expr, $g:expr) => (
        flat_map!(__impl $i, call!($f), call!($g))
    );
    (__impl $i:expr, $submac:ident!( $($args:tt)* ), $submac2:ident!( $($args2:tt)* )) => (
        nom::combinator::map_parserc($i, move |i| {$submac!(i, $($args)*)}, move |i| {$submac2!(i, $($args2)*)})
    );
);
