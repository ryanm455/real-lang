# Real API

## Entry point

### `apple`

```real-lang
pub fn apple(x: Optional<Int>) -> Optional<Int>;
```

### `façade`

```real-lang
pub fn façade<T: Read<Item: Copyable>>(consuming value: T) -> T;
```

### `zebra`

```real-lang
pub fn zebra() -> Int;
```

## Module `alpha`

### `Box`

```real-lang
pub struct Box<T: Copyable> {
    let value: T;
    pub type View<U> = (T, U);
    pub fn get(self: Self) -> T;
}
```

### `Choice`

```real-lang
pub enum Choice<T> {
    case none;
    case some(T);
}
```

### `Names`

```real-lang
pub type Names<T> = Array<T>;
```

### `Read`

```real-lang
pub protocol Read {
    type Item;
    fn read(self: Self) -> Self.Item;
}
```

## Module `zeta`

### `invoke`

```real-lang
pub fn invoke(callback: fn(Int) -> Int, value: Int) -> Int;
```

### `touch`

```real-lang
pub fn touch(mut value: Int);
```
