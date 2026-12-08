// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only
//! The index and the reads of a running slot made of temporary files, one per partition, with
//! the ext4 and EROFS images of the image-build tests as built images.

use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File};
use std::io;
use std::path::PathBuf;
use std::rc::Rc;
use std::str::FromStr;
use std::sync::Arc;

use byte_io::{MemorySource, read_all, to_len};
use fs_read::ImageFiles;
use fs_read::testing::{FailingSource, bytes::incompressible};
use release::{
    Base64Bytes, BuiltImage, Content, Delta, DeltaPiece, DeltaPieces, Edit, FormatVersion,
    GitRepository, Image, ImagePath, PartitionName, Release, ReleaseParts, RepositoryPath, Source,
    SourceBlob, SourceIndex, UncompressedPayload, WrittenImage,
};
use sha256::Sha256Digest;
use sparse_image::raw_image;
use tempfile::TempDir;
use update_core::fake_build::{DEVICE, build_package, build_package_facts};
use update_core::{FetchFailure, Piece, PieceSink, PieceSource, RetryReport};

use super::*;
use crate::index::find_held_pieces;

const EXT4_IMAGE: &[u8] =
    include_bytes!("../../../../../build/dist-package/crates/image-build/tests/fixtures/ext4.simg");
const EROFS_IMAGE: &[u8] = include_bytes!(
    "../../../../../build/dist-package/crates/image-build/tests/fixtures/erofs.simg"
);
const UNFREE_PATHS: [&str; 3] = ["lines.txt", "random.bin", "short.txt"];

fn parse_partition(name: &str) -> PartitionName {
    name.parse().unwrap()
}

fn raw(sparse: &[u8]) -> Vec<u8> {
    let image = raw_image(Rc::new(MemorySource::new(sparse.to_vec()))).unwrap();
    let mut bytes = vec![0; usize::try_from(image.len()).unwrap()];
    image.read_at(0, &mut bytes).unwrap();
    bytes
}

fn read_image_file(image: &[u8], path: &str) -> Vec<u8> {
    let files = ImageFiles::open(Rc::new(MemorySource::new(image.to_vec()))).unwrap();
    read_all(&*files.file(path).unwrap().unwrap().body).unwrap()
}

fn build_blob(path: &str, bytes: &[u8]) -> SourceBlob {
    SourceBlob {
        source: SourceIndex(0),
        path: RepositoryPath::from_str(path).unwrap(),
        sha256: Sha256Digest::of(bytes),
        size: to_len(bytes.len()),
    }
}

/// The content of the file `path` of `image` as the release lists it, fetched as it is.
fn list_unedited(image: &[u8], path: &str) -> Content {
    Content::Fetched {
        blob: build_blob(path, &read_image_file(image, path)),
        edit: None,
    }
}

/// The built image of `image` whose unfree files are listed by `contents`.
fn build_built_image(image: &[u8], contents: BTreeMap<ImagePath, Content>) -> Image {
    Image::Built(BuiltImage {
        size: to_len(image.len()),
        sha256: Sha256Digest::of(image),
        free_bytes: WrittenImage {
            sha256: Sha256Digest::of(b"the free bytes"),
            size: 14,
        },
        unfree_files: contents,
    })
}

fn list_unfree_files(image: &[u8]) -> BTreeMap<ImagePath, Content> {
    UNFREE_PATHS
        .iter()
        .map(|path| (path.parse().unwrap(), list_unedited(image, path)))
        .collect()
}

fn build_shipped_image(bytes: &[u8]) -> Image {
    Image::Shipped {
        sha256: Sha256Digest::of(bytes),
        size: to_len(bytes.len()),
    }
}

/// A release whose payload writes `images`, with a payload whose sizes add up.
fn build_release(images: BTreeMap<PartitionName, Image>) -> Release {
    let images_size: u64 = images.values().map(Image::size).sum();
    let uses_git = images
        .values()
        .any(|image| matches!(image, Image::Built(_)));
    let partitions = images
        .keys()
        .map(|name| (name.clone(), Vec::new()))
        .collect();
    let metadata_file = WrittenImage {
        sha256: Sha256Digest::of(b"the metadata"),
        size: 11,
    };
    let payload = UncompressedPayload {
        metadata_file,
        metadata_size: 10,
        signatures: Base64Bytes::new(vec![1]),
        sha256: Sha256Digest::of(b"the payload"),
        size: images_size + 12,
    };
    let sources = uses_git
        .then(|| {
            Source::Git(GitRepository {
                repository: "maker/vendor".parse().unwrap(),
                commit: "0123456789abcdef0123456789abcdef01234567".parse().unwrap(),
            })
        })
        .into_iter()
        .collect();
    Release::new(ReleaseParts {
        format: FormatVersion::LATEST,
        device: DEVICE.parse().unwrap(),
        build: "build1".parse().unwrap(),
        requirements: Vec::new(),
        sources,
        images,
        install: Vec::new(),
        package: build_package(build_package_facts(), partitions, Some(payload)),
    })
    .unwrap()
}

/// The partitions of a running slot as files in a temporary folder, opened by name. A name in
/// `refused` fails with its error kind.
struct FakeOpener {
    folder: TempDir,
    refused: BTreeMap<PartitionName, io::ErrorKind>,
}

impl FakeOpener {
    fn new() -> Self {
        Self {
            folder: tempfile::tempdir().unwrap(),
            refused: BTreeMap::new(),
        }
    }

    fn path_of(&self, partition: &str) -> PathBuf {
        self.folder.path().join(partition)
    }

    fn with_partition(self, partition: &str, bytes: &[u8]) -> Self {
        fs::write(self.path_of(partition), bytes).unwrap();
        self
    }

    fn refusing(mut self, partition: &str, kind: io::ErrorKind) -> Self {
        let _first_refusal = self.refused.insert(parse_partition(partition), kind);
        self
    }
}

impl PartitionOpener for FakeOpener {
    fn open(&self, partition: &PartitionName) -> io::Result<File> {
        match self.refused.get(partition) {
            Some(kind) => Err((*kind).into()),
            None => File::open(self.path_of(partition.as_str())),
        }
    }
}

struct NoRetries;

impl RetryReport<()> for NoRetries {
    fn report_failed_try(&self, _problem: &(), _failed_tries: u32) {}
}

async fn index(release: &Release, opener: FakeOpener) -> (RunningSlot, Arc<FakeOpener>) {
    let opener = Arc::new(opener);
    let shared: Arc<dyn PartitionOpener> = Arc::<FakeOpener>::clone(&opener);
    let slot = RunningSlot::index(release, shared, None).await;
    (slot, opener)
}

/// The bytes that `slot` writes for `piece` after `received` bytes, or why it stopped.
async fn fetch(
    slot: &RunningSlot,
    piece: Piece,
    received: u64,
) -> Result<Vec<u8>, FetchFailure<(), ()>> {
    let (sink, mut arriving) = PieceSink::for_tests(received);
    let collect = async {
        let mut bytes = Vec::new();
        while let Some(chunk) = arriving.recv().await {
            bytes.extend_from_slice(&chunk);
        }
        bytes
    };
    let (fetched, bytes) = futures::join!(
        PieceSource::<(), ()>::fetch(slot, &piece, sink, &NoRetries),
        collect
    );
    fetched.map(|()| bytes)
}

fn whole_piece(bytes: &[u8]) -> Piece {
    update_core::test_pieces::build_piece(bytes)
}

mod whole_images {
    use super::*;

    fn build_boot() -> Vec<u8> {
        incompressible(3 * 4096 + 100, 1)
    }

    #[tokio::test]
    async fn a_partition_that_starts_with_the_image_holds_it_and_reads_exactly_its_bytes() {
        let boot = build_boot();
        let release = build_release([(parse_partition("boot"), build_shipped_image(&boot))].into());
        let longer = [boot.as_slice(), &[0; 4096]].concat();
        let (slot, _opener) =
            index(&release, FakeOpener::new().with_partition("boot", &longer)).await;
        assert!(slot.holds(&whole_piece(&boot)));
        assert_eq!(slot.held_bytes(), to_len(boot.len()));
        assert!(
            fetch(&slot, whole_piece(&boot), 0).await.unwrap() == boot,
            "the fetched bytes differ from the image"
        );
    }

    #[tokio::test]
    async fn a_partition_that_differs_in_one_byte_does_not_hold_the_image() {
        let boot = build_boot();
        let release = build_release([(parse_partition("boot"), build_shipped_image(&boot))].into());
        let mut changed = boot.clone();
        changed[4096] ^= 1;
        let (slot, _opener) =
            index(&release, FakeOpener::new().with_partition("boot", &changed)).await;
        assert!(!slot.holds(&whole_piece(&boot)));
    }

    #[tokio::test]
    async fn a_partition_one_byte_shorter_than_the_image_does_not_hold_it() {
        let boot = build_boot();
        let release = build_release([(parse_partition("boot"), build_shipped_image(&boot))].into());
        let opener = FakeOpener::new().with_partition("boot", &boot[..boot.len() - 1]);
        let (slot, _opener) = index(&release, opener).await;
        assert!(!slot.holds(&whole_piece(&boot)));
    }

    #[tokio::test]
    async fn a_refused_partition_holds_nothing_and_the_others_are_still_indexed() {
        let boot = build_boot();
        let dtbo = incompressible(4096, 2);
        let vbmeta = incompressible(4096, 3);
        let release = build_release(
            [
                (parse_partition("boot"), build_shipped_image(&boot)),
                (parse_partition("dtbo"), build_shipped_image(&dtbo)),
                (parse_partition("vbmeta"), build_shipped_image(&vbmeta)),
            ]
            .into(),
        );
        let opener = FakeOpener::new()
            .with_partition("boot", &boot)
            .refusing("dtbo", io::ErrorKind::NotFound)
            .refusing("vbmeta", io::ErrorKind::PermissionDenied);
        let (slot, _opener) = index(&release, opener).await;
        assert!(slot.holds(&whole_piece(&boot)));
        assert!(!slot.holds(&whole_piece(&dtbo)));
        assert!(!slot.holds(&whole_piece(&vbmeta)));
    }

    #[tokio::test]
    async fn the_index_reports_each_partition_it_has_read() {
        let boot = build_boot();
        let dtbo = incompressible(4096, 2);
        let release = build_release(
            [
                (parse_partition("boot"), build_shipped_image(&boot)),
                (parse_partition("dtbo"), build_shipped_image(&dtbo)),
            ]
            .into(),
        );
        let opener: Arc<dyn PartitionOpener> = Arc::new(
            FakeOpener::new()
                .with_partition("boot", &boot)
                .refusing("dtbo", io::ErrorKind::NotFound),
        );
        let reported = std::sync::Mutex::new(Vec::new());
        let report = |progress| reported.lock().unwrap().push(progress);
        let slot = RunningSlot::index(&release, opener, Some(&report)).await;
        assert!(slot.holds(&whole_piece(&boot)));
        let progress = |indexed| IndexProgress { indexed, total: 2 };
        assert_eq!(
            reported.into_inner().unwrap(),
            [progress(0), progress(1), progress(2)]
        );
    }

    #[tokio::test]
    async fn a_missing_partition_file_holds_nothing() {
        let boot = build_boot();
        let release = build_release([(parse_partition("boot"), build_shipped_image(&boot))].into());
        let (slot, _opener) = index(&release, FakeOpener::new()).await;
        assert_eq!(slot.held_bytes(), 0);
    }

    #[test]
    fn a_read_error_while_hashing_holds_nothing() {
        let boot = build_boot();
        let image = build_shipped_image(&boot);
        let failing = FailingSource::new(boot.clone());
        failing.fail_reads_of(4096..4097);
        let found = find_held_pieces(Rc::new(failing), &parse_partition("boot"), &image);
        assert!(matches!(found, Err(SlotReadError::Read(_))), "{found:?}");
    }

    #[tokio::test]
    async fn a_fetch_continues_after_the_bytes_already_received() {
        let boot = build_boot();
        let release = build_release([(parse_partition("boot"), build_shipped_image(&boot))].into());
        let (slot, _opener) =
            index(&release, FakeOpener::new().with_partition("boot", &boot)).await;
        assert!(
            fetch(&slot, whole_piece(&boot), 5000).await.unwrap() == boot[5000..],
            "the fetched bytes differ from the rest of the image"
        );
    }

    #[tokio::test]
    async fn a_read_error_after_the_index_ends_the_fetch_as_unreadable() {
        let boot = build_boot();
        let release = build_release([(parse_partition("boot"), build_shipped_image(&boot))].into());
        let (slot, opener) = index(&release, FakeOpener::new().with_partition("boot", &boot)).await;
        File::options()
            .write(true)
            .open(opener.path_of("boot"))
            .unwrap()
            .set_len(100)
            .unwrap();
        assert!(matches!(
            fetch(&slot, whole_piece(&boot), 0).await,
            Err(FetchFailure::Unreadable(_))
        ));
    }

    #[tokio::test]
    async fn a_closed_sink_ends_the_fetch_as_a_refused_write() {
        let boot = build_boot();
        let release = build_release([(parse_partition("boot"), build_shipped_image(&boot))].into());
        let (slot, _opener) =
            index(&release, FakeOpener::new().with_partition("boot", &boot)).await;
        let (sink, arriving) = PieceSink::for_tests(0);
        drop(arriving);
        assert!(matches!(
            PieceSource::<(), ()>::fetch(&slot, &whole_piece(&boot), sink, &NoRetries).await,
            Err(FetchFailure::WriteRefused)
        ));
    }

    #[tokio::test]
    async fn a_piece_that_the_slot_does_not_hold_ends_the_fetch_as_unreadable() {
        let slot = RunningSlot::default();
        assert!(matches!(
            fetch(&slot, whole_piece(b"not held"), 0).await,
            Err(FetchFailure::Unreadable(_))
        ));
    }
}

mod built_images {
    use super::*;

    fn installed_piece(image: &[u8], path: &str) -> Piece {
        whole_piece(&read_image_file(image, path))
    }

    async fn index_built(
        sparse: &[u8],
        edit_contents: impl FnOnce(&mut BTreeMap<ImagePath, Content>),
    ) -> (RunningSlot, Vec<u8>, Arc<FakeOpener>) {
        let image = raw(sparse);
        let mut contents = list_unfree_files(&image);
        edit_contents(&mut contents);
        let release = build_release(
            [(
                parse_partition("system"),
                build_built_image(&image, contents),
            )]
            .into(),
        );
        let (slot, opener) =
            index(&release, FakeOpener::new().with_partition("system", &image)).await;
        (slot, image, opener)
    }

    async fn check_unchanged_files_are_held_and_read(sparse: &[u8]) {
        let (slot, image, _opener) = index_built(sparse, |_| {}).await;
        for path in UNFREE_PATHS {
            let piece = installed_piece(&image, path);
            assert!(slot.holds(&piece), "{path}");
            assert!(
                fetch(&slot, piece, 0).await.unwrap() == read_image_file(&image, path),
                "the fetched bytes differ from {path}"
            );
        }
    }

    #[tokio::test]
    async fn the_unchanged_files_of_an_ext4_partition_are_held_and_read_by_inode() {
        check_unchanged_files_are_held_and_read(EXT4_IMAGE).await;
    }

    #[tokio::test]
    async fn the_unchanged_files_of_an_erofs_partition_are_held_and_read_by_inode() {
        check_unchanged_files_are_held_and_read(EROFS_IMAGE).await;
    }

    #[tokio::test]
    async fn a_file_of_the_listed_size_with_other_bytes_is_not_held() {
        let other = Sha256Digest::of(b"other bytes");
        let (slot, image, _opener) = index_built(EXT4_IMAGE, |contents| {
            let content = contents.get_mut(&"random.bin".parse().unwrap()).unwrap();
            if let Content::Fetched { blob, .. } = content {
                blob.sha256 = other;
            }
        })
        .await;
        let size = installed_piece(&image, "random.bin").size;
        assert!(!slot.holds(&Piece {
            sha256: other,
            size
        }));
        assert!(slot.holds(&installed_piece(&image, "short.txt")));
    }

    #[tokio::test]
    async fn a_file_of_another_size_than_listed_is_not_held() {
        let (slot, image, _opener) = index_built(EXT4_IMAGE, |contents| {
            let content = contents.get_mut(&"short.txt".parse().unwrap()).unwrap();
            if let Content::Fetched { blob, .. } = content {
                blob.size += 1;
            }
        })
        .await;
        let actual = installed_piece(&image, "short.txt");
        let listed = Piece {
            size: actual.size + 1,
            ..actual
        };
        assert!(!slot.holds(&listed));
        assert!(!slot.holds(&actual));
    }

    #[tokio::test]
    async fn a_file_missing_from_the_partition_is_not_held() {
        let missing = b"a file that the partition does not have\n";
        let (slot, ..) = index_built(EXT4_IMAGE, |contents| {
            let _added = contents.insert(
                "missing.txt".parse().unwrap(),
                Content::Fetched {
                    blob: build_blob("missing.txt", missing),
                    edit: None,
                },
            );
        })
        .await;
        assert!(!slot.holds(&whole_piece(missing)));
    }

    #[tokio::test]
    async fn an_edited_file_is_held_as_the_installed_file_and_not_as_its_blob() {
        let blob_bytes = b"the blob before its edit\n";
        let (slot, image, _opener) = index_built(EXT4_IMAGE, |contents| {
            let path: ImagePath = "short.txt".parse().unwrap();
            let installed = Piece::installed(&contents[&path]);
            let _replaced = contents.insert(
                path,
                Content::Fetched {
                    blob: build_blob("short.txt", blob_bytes),
                    edit: Some(Edit {
                        delta: Delta::Inline {
                            pieces: DeltaPieces(vec![DeltaPiece::Literal {
                                bytes: Base64Bytes::new(vec![
                                    0;
                                    usize::try_from(installed.size)
                                        .unwrap()
                                ]),
                            }]),
                        },
                        sha256: installed.sha256,
                        size: installed.size,
                    }),
                },
            );
        })
        .await;
        assert!(slot.holds(&installed_piece(&image, "short.txt")));
        assert!(!slot.holds(&whole_piece(blob_bytes)));
    }

    #[tokio::test]
    async fn a_file_fetch_continues_after_the_bytes_already_received() {
        let (slot, image, _opener) = index_built(EROFS_IMAGE, |_| {}).await;
        let lines = read_image_file(&image, "lines.txt");
        assert!(
            fetch(&slot, whole_piece(&lines), 1000).await.unwrap() == lines[1000..],
            "the fetched bytes differ from the rest of lines.txt"
        );
    }

    #[tokio::test]
    async fn a_filesystem_unreadable_after_the_index_ends_the_fetch_as_unreadable() {
        let (slot, image, opener) = index_built(EXT4_IMAGE, |_| {}).await;
        fs::write(opener.path_of("system"), vec![0; 4096]).unwrap();
        assert!(matches!(
            fetch(&slot, installed_piece(&image, "lines.txt"), 0).await,
            Err(FetchFailure::Unreadable(_))
        ));
    }

    #[tokio::test]
    async fn a_partition_without_a_known_filesystem_holds_nothing() {
        let image = raw(EXT4_IMAGE);
        let release = build_release(
            [(
                parse_partition("system"),
                build_built_image(&image, list_unfree_files(&image)),
            )]
            .into(),
        );
        let opener = FakeOpener::new().with_partition("system", &vec![0; image.len()]);
        let (slot, _opener) = index(&release, opener).await;
        assert_eq!(slot.held_bytes(), 0);
    }

    #[tokio::test]
    async fn a_piece_held_by_two_partitions_keeps_one_place() {
        let image = raw(EXT4_IMAGE);
        let release = build_release(
            [
                (
                    parse_partition("system"),
                    build_built_image(&image, list_unfree_files(&image)),
                ),
                (
                    parse_partition("product"),
                    build_built_image(&image, list_unfree_files(&image)),
                ),
            ]
            .into(),
        );
        let opener = FakeOpener::new()
            .with_partition("system", &image)
            .with_partition("product", &image);
        let (slot, _opener) = index(&release, opener).await;
        let held: BTreeSet<_> = UNFREE_PATHS
            .iter()
            .map(|path| installed_piece(&image, path))
            .collect();
        assert_eq!(
            slot.held_bytes(),
            held.iter().map(|piece| piece.size).sum::<u64>()
        );
        assert!(
            slot.held
                .values()
                .all(|place| place.partition() == &parse_partition("product"))
        );
    }
}
