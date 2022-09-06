cargo build --release
mkdir ./release
cp ./target/release/cli ./release/lang
cp -r ./std ./release/std
zip -r ./release.zip ./release
rm -rf ./release