# partial_borrows — прототип

Частичные заимствования полей через границу вызова метода. Зависимости только
времени компиляции: `syn`, `quote`, `proc-macro2`.

```rust
use partial_borrows::{partial, partial_borrows};

#[partial_borrows]
pub struct MyVec<T> { buf: Vec<T>, len: usize }

#[partial_borrows]
impl<T> MyVec<T> {
    #[borrows(mut buf)]
    pub fn first_mut(&mut self) -> Option<&mut T> { self.buf.first_mut() }

    #[borrows(len)]
    pub fn len(&self) -> usize { self.len }
}

let mut v = MyVec::new(vec![1, 2, 3]);
partial!(v: MyVec => {
    let x = v.first_mut();
    let n = v.len();        // компилируется: buf и len не пересекаются
    *x.unwrap() += n;
});
```

Формы блока:

- `partial!(v: Type => { .. })` — `v` это значение, `&mut Type` или `Box<Type>`; годится и `self`;
- `partial!(name = expr: Type => { .. })` — для произвольного места, например `t = &mut w.t`;
- `partial!(a: A, b: B => { .. })` — несколько объектов;
- после `=>` можно писать и одно выражение без скобок.

Значение блока может заимствовать из объекта:

```rust
fn first_and_stats(v: &mut MyVec<i32>) -> (Option<&mut i32>, &Stats) {
    partial!(v: MyVec => (v.first_mut(), v.stats()))
}
```

Вне `partial!` методы остаются обычными методами: заимствуют `self` целиком,
действуют обычные правила borrow checker'а.

Метод, которому нужен весь `self`, и `Self` в `partial!`:

```rust
#[partial_borrows]
impl Graph {
    #[borrows(mut nodes)]                fn nodes_mut(&mut self) -> IterMut<'_, Node> { .. }
    #[borrows(mut edges, mut detached)]  fn detach_node(&mut self, node: &mut Node) { .. }

    #[borrows(*)]
    pub fn detach_all(&mut self) {
        partial!(self: Self => {
            for node in self.nodes_mut() {
                self.detach_node(node);
            }
        });
    }
}
```

Приёмником метода с `#[borrows(поля)]` может быть любая ссылка на `self`:

```rust
#[borrows(mut lines)]        fn push(self: &mut Box<Self>, line: &str) { .. }
#[borrows(edits)]            fn edits(self: &Rc<Self>) -> u32 { .. }
#[borrows(mut title)]        fn retitle(mut self: Pin<&mut Self>, title: &str) { .. }
#[borrows(*)]                fn into_title(self: Box<Self>) -> String { .. }
```

Через view такой метод занимает только свои поля, чем бы ни владел объектом
вызывающий. Метод, который принимает `self` по значению (`self`, `Box<Self>`,
`Rc<Self>`), потребляет объект целиком, поэтому помечается `#[borrows(*)]`.

## Сообщения об ошибках

Ошибки указывают на код пользователя и называют поле. Конфликт заимствований:

```text
error[E0499]: cannot borrow `*v.buf` as mutable more than once at a time
  |
7 |         let x = v.first_mut();
  |                 ----------- first mutable borrow occurs here
8 |         let y = v.first_mut();
  |                 ^^^^^^^^^^^ second mutable borrow occurs here
```

Методу не хватает полей вызывающего:

```text
error: method `g` borrows `mut b`, which `f` does not have: it declares #[borrows(a)]
   |
10 |     fn f(&mut self) { self.g() }
   |                       ^^^^^^
```

Опечатка в `#[borrows(..)]`:

```text
error: struct `S` has no field `bug`; its fields are: `buf`, `len`
  |
7 |     #[borrows(mut bug, len)]
  |                   ^^^
```

Так же точечно сообщается:

- о записи в поле, объявленное без `mut`:
  ``cannot assign to `__self.a.a`, which is behind a `&` reference``;
- о вызове `#[borrows(*)]`-метода на view;
- о числе аргументов: ``method `push` takes 1 argument but 2 were supplied``;
- о приватном поле: ``field `buf` of struct `my::__MyVec__f_buf` is private``.

В сообщениях компилятора `*v.buf` это поле `buf` объекта `v`, а `__self.a.a` это
`self.a` в теле метода.

## Что генерируется

Для `struct S { a: A, b: B }`:

- тип-handle на каждое поле: `#[repr(transparent)] struct __S__f_a { .., a: A }`.
  Его член `a` имеет видимость исходного поля, поэтому handle даёт к данным
  ровно тот доступ, что и сама структура;
- view `__S__View { pub a: &mut __S__f_a, pub b: &mut __S__f_b }`. Для borrow
  checker'а `*view.a` и `*view.b` — разные места;
- `__partial_view(&mut self)`, который делит `&mut S` на ссылки на handle'ы.
  Здесь единственный `unsafe` во всём сгенерированном коде: приведение
  `&mut A` к `&mut __S__f_a` (обёртка прозрачная, раскладка та же);
- макрос `__S__field!` (имя поля → тип handle) и реэкспорт `__S__pb` самого
  крейта `partial_borrows`, через который сгенерированные макросы находят его
  скрытые proc-макросы из любого крейта.

Для метода `m` с `#[borrows(mut a)]`:

- помощник `S::__partial_m(witness, args.., &mut handle_a)` с телом метода, где
  `self.a` заменено на доступ через handle. Сам метод не меняется;
- скрытый `macro_rules!` «носитель» `__S__borrows_of_m!`, который знает список
  полей метода.

`partial!(v: S => ..)` создаёт view в переменной с тем же именем `v` и
переписывает `v.m(args)` в вызов носителя, а `v.field` — в доступ через handle.
Носитель добавляет к вызову список полей метода и передаёт всё скрытому
proc-макросу `__call!`. Тот сверяет список с тем, что может дать вызывающий, и
строит вызов помощника: `S::__partial_m(v.__ty, args.., &mut *v.a)`. View хранит
ссылки с временем жизни заимствования `v`, поэтому ссылки, полученные в блоке,
могут его покинуть.

Носитель нужен, потому что proc-макросы не видят вход друг друга и не знают типов,
а список полей должен появиться в месте вызова синтаксически. Носитель один на
метод, поэтому `impl`-блоков может быть сколько угодно.

## Правила и ограничения

1. В блоке `#[partial_borrows] impl` каждый метод с `self` обязан иметь
   `#[borrows(..)]`. Функции без `self` (`new` и т. п.) разрешены. Метод, которому
   нужен весь `self`, помечается `#[borrows(*)]`: он остаётся как написан, а его
   вызов на view даёт понятную ошибку.
2. Все `#[partial_borrows] impl` должны лежать в модуле структуры: там ищутся
   носители и макрос `__S__field!`. Блок во вложенном модуле (`impl super::S`)
   работает, если модуль структуры реэкспортирует его содержимое:
   `pub use inner::*;`.
3. Из другого модуля в `partial!` пишется путь к типу: `partial!(v: my::MyVec => ..)`.
   Короткое имя работает в модуле структуры или после `use my::*`. После
   `use my::MyVec` короткое имя даёт ошибку «cannot find macro `__MyVec__borrows_of_len`»:
   импорт типа не приносит носители.
4. Только структуры с именованными полями и только inherent `impl`. Приёмник
   метода с `#[borrows(поля)]` — ссылка на `self` в любой записи (`&self`,
   `&mut self`, `self: &Self`, `self: &mut Box<Self>`, `self: &Rc<Self>`,
   `self: Pin<&mut Self>`), в типе приёмника должна быть ровно одна ссылка.
   Приёмник по значению допустим только с `#[borrows(*)]`.
5. Вызов на view метода из обычного (непомеченного) `impl`-блока даёт ошибку
   «cannot find macro `__Type__borrows_of_method`» с указателем на имя метода.
   Если рядом есть носитель с похожим именем, компилятор добавит к ней
   бесполезную подсказку про него.
6. Лишние поля в `#[borrows(..)]` и лишний `mut` не диагностируются: метод просто
   займёт больше, чем ему нужно.
7. `Self` как тип в `partial!` работает только внутри блока `#[partial_borrows] impl`
   (в любом его методе или функции) и только если макрос вызван под именем
   `partial!`. Имя типа туда подставляет атрибут блока; сам `partial!` его не знает.
8. Скрытые лайфтаймы в путях возвращаемого типа надо писать явно: `Iter<'_, T>`.
9. Внутри блока имя `v` обозначает view, а не сам объект: годятся `v.method(..)`
   и `v.field`, а `takes(&v)` даст ошибку типов с `__S__View`. Объект снова
   доступен после блока. Исключение — `self`: его view называется `__self`, и
   голый `self` остаётся объектом. Если имя в блоке перекрыть (`let v = ..`,
   `|v| ..`), переписанные вызовы уйдут к новой переменной и не скомпилируются
   (раньше они молча уходили к внешнему объекту).
10. Тело метода дублируется в помощнике. Ошибка типов в теле показывается один
    раз, а ошибка borrow checker'а — дважды: для метода (`self.a`) и для
    помощника (`__self.a.a`).
11. Аргументы вычисляются до заимствования полей, так что `v.push(v.len())`
    работает, как с обычными методами.
12. Сгенерированный `unsafe` не пройдёт в крейте с `#![forbid(unsafe_code)]`
    (`deny` допустим). Тесты проходят под Miri (Stacked Borrows и Tree Borrows).
13. Имена с `__` — внутренние. Ручной вызов `__partial_view()` даёт `&mut` на
    handle'ы, и через `mem::swap` можно обменять поля двух объектов в обход
    приватности. Внутри `partial!` view доступен под именем переменной, так что
    там это тоже возможно; контракт стоит помнить.
14. Крейт, где объявлена структура, должен видеть `partial_borrows` под этим
    именем (`::partial_borrows`): на него ссылается реэкспорт `__S__pb`. Крейтам,
    которые только вызывают `partial!` для чужого типа, имя не важно.
15. Тело метода и блок `partial!` переписываются по токенам, а не по дереву:
    так правила действуют и внутри макросов (`assert_eq!(v.len(), 2)`). Поэтому
    `impl`-блок или замыкание с собственным `self` внутри тела метода будут
    переписаны неверно.

## Проверка

```sh
cargo test                  # 16 тестов: demo/src/main.rs и demo/tests/*.rs
./check_fail.sh             # 35 примеров, которые обязаны не компилироваться
cargo clippy --all-targets
cargo +nightly miri test    # nightly нужен только самому Miri
```

Каждый файл в `compile_fail/` начинается со строк `//~ текст` (обязан быть в
выводе компилятора) и `//~! текст` (не должен в нём быть). Так закреплены и
тексты ошибок, и место, на которое они указывают.
