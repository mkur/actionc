// Only compiler executables include this module. Library callers own their allocator.
#[cfg(feature = "cli-mimalloc")]
#[global_allocator]
static ALLOCATOR: mimalloc::MiMalloc = mimalloc::MiMalloc;
