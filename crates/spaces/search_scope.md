Only `Spaces::search_scope` creates a `SearchScope`.

The names resolve from outside and a scope can be read:

```rust
fn origin(scope: &spaces::SearchScope) -> kernel::SpaceId {
    scope.origin()
}
```

It cannot be written down:

```compile_fail,E0451
fn forge(origin: kernel::SpaceId) -> spaces::SearchScope {
    spaces::SearchScope { origin, linked: Default::default() }
}
```

Its constructor is private:

```compile_fail,E0624
fn forge(origin: &spaces::Space) -> spaces::SearchScope {
    spaces::SearchScope::new(origin, &[])
}
```

And there is no default one:

```compile_fail,E0277
fn forge() -> spaces::SearchScope {
    Default::default()
}
```
