fn main() {
    let fds = protox::compile(["proto/tak.proto"], ["proto"]).expect("compile tak.proto");
    prost_build::Config::new()
        .compile_fds(fds)
        .expect("generate prost types");
}
