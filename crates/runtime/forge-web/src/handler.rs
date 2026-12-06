#![allow(non_snake_case)] // macro-generated extractor bindings use A, B, C…

use crate::extract::{FromRequest, FromRequestParts};
use crate::response::{IntoResponse, WebResponse};
use crate::RequestEnv;
use std::future::Future;
use std::marker::PhantomData;
use std::pin::Pin;
use std::sync::Arc;

pub trait ErasedHandler: Send + Sync {
    fn call<'a>(
        &'a self,
        env: &'a mut RequestEnv,
    ) -> Pin<Box<dyn Future<Output = WebResponse> + Send + 'a>>;
}

pub struct HandlerFn<F, Args> {
    f: F,
    _args: PhantomData<fn() -> Args>,
}

impl<F, Args> HandlerFn<F, Args> {
    pub fn new(f: F) -> Arc<Self> {
        Arc::new(Self {
            f,
            _args: PhantomData,
        })
    }
}

macro_rules! impl_handler {
    ( $($ty:ident),* ) => {
        impl<F, Fut, Res, $($ty,)*> ErasedHandler for HandlerFn<F, ($($ty,)*)>
        where
            F: Fn($($ty,)*) -> Fut + Send + Sync + 'static,
            Fut: Future<Output = Res> + Send + 'static,
            Res: IntoResponse,
            $( $ty: FromRequestParts + Send, )*
        {
            fn call<'a>(
                &'a self,
                env: &'a mut RequestEnv,
            ) -> Pin<Box<dyn Future<Output = WebResponse> + Send + 'a>> {
                Box::pin(async move {
                    // Extract parts sequentially (no body extractors in this arity).
                    #[allow(unused_variables)]
                    let env_ref = &*env;
                    $(
                        let $ty = match $ty::from_parts(env_ref).await {
                            Ok(v) => v,
                            Err(e) => return WebResponse::from_error(&e),
                        };
                    )*
                    (self.f)($($ty,)*).await.into_response()
                })
            }
        }
    };
}

impl_handler!();
impl_handler!(A);
impl_handler!(A, B);
impl_handler!(A, B, C);
impl_handler!(A, B, C, D);
impl_handler!(A, B, C, D, E);
impl_handler!(A, B, C, D, E, G);
impl_handler!(A, B, C, D, E, G, H);
impl_handler!(A, B, C, D, E, G, H, I);

/// Handler with one body extractor at the end: (Parts..., Body).
pub struct HandlerFnBody<F, Parts, Body> {
    f: F,
    _marker: PhantomData<fn() -> (Parts, Body)>,
}

impl<F, Parts, Body> HandlerFnBody<F, Parts, Body> {
    pub fn new(f: F) -> Arc<Self> {
        Arc::new(Self {
            f,
            _marker: PhantomData,
        })
    }
}

macro_rules! impl_handler_body {
    ( $($ty:ident),* ) => {
        impl<F, Fut, Res, Body, $($ty,)*> ErasedHandler for HandlerFnBody<F, ($($ty,)*), Body>
        where
            F: Fn($($ty,)* Body) -> Fut + Send + Sync + 'static,
            Fut: Future<Output = Res> + Send + 'static,
            Res: IntoResponse,
            Body: FromRequest + Send,
            $( $ty: FromRequestParts + Send, )*
        {
            fn call<'a>(
                &'a self,
                env: &'a mut RequestEnv,
            ) -> Pin<Box<dyn Future<Output = WebResponse> + Send + 'a>> {
                Box::pin(async move {
                    $(
                        let $ty = {
                            let r = $ty::from_parts(env).await;
                            match r {
                                Ok(v) => v,
                                Err(e) => return WebResponse::from_error(&e),
                            }
                        };
                    )*
                    let body = match Body::from_request(env).await {
                        Ok(v) => v,
                        Err(e) => return WebResponse::from_error(&e),
                    };
                    (self.f)($($ty,)* body).await.into_response()
                })
            }
        }
    };
}

impl_handler_body!();
impl_handler_body!(A);
impl_handler_body!(A, B);
impl_handler_body!(A, B, C);
impl_handler_body!(A, B, C, D);
impl_handler_body!(A, B, C, D, E);
impl_handler_body!(A, B, C, D, E, G);
impl_handler_body!(A, B, C, D, E, G, H);
impl_handler_body!(A, B, C, D, E, G, H, I);
