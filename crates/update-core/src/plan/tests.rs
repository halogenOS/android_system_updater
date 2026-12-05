// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

use update_metadata::PayloadHeader;

use super::*;
use crate::testing::{OPERATION_LEN, TestRelease, build_offered_release, build_test_release};

/// The release with the signed manifest changed by `edit`, and its metadata file. The release
/// lists the new metadata file, so the plan reads the changed manifest.
fn with_manifest(
    test: &TestRelease,
    edit: impl FnOnce(&mut DeltaArchiveManifest),
) -> (release::Release, Vec<u8>) {
    let header =
        PayloadHeader::parse(&test.metadata_file[..PayloadHeader::LEN].try_into().unwrap())
            .unwrap();
    let manifest_end = PayloadHeader::LEN + usize::try_from(header.manifest_len).unwrap();
    let mut manifest =
        DeltaArchiveManifest::decode(&test.metadata_file[PayloadHeader::LEN..manifest_end])
            .unwrap();
    edit(&mut manifest);
    let manifest = manifest.encode_to_vec();
    let metadata_file = [
        PayloadHeader {
            manifest_len: to_len(manifest.len()),
            metadata_signature_len: header.metadata_signature_len,
        }
        .to_bytes()
        .as_slice(),
        &manifest,
        &test.metadata_file[manifest_end..],
    ]
    .concat();
    let release = test.build_changed_release(|parts| {
        let payload = parts.package.uncompressed_payload.as_mut().unwrap();
        payload.size = payload.size - payload.metadata_file.size + to_len(metadata_file.len());
        payload.metadata_file = release::WrittenImage {
            sha256: Sha256Digest::of(&metadata_file),
            size: to_len(metadata_file.len()),
        };
        payload.metadata_size = to_len(PayloadHeader::LEN + manifest.len());
    });
    (release, metadata_file)
}

fn read_plan_fault(test: &TestRelease, edit: impl FnOnce(&mut DeltaArchiveManifest)) -> PlanFault {
    let (release, metadata_file) = with_manifest(test, edit);
    PayloadPlan::new(&build_offered_release(&release), &metadata_file, &|_| false).unwrap_err()
}

#[test]
fn the_plan_lays_out_the_payload_that_the_signing_run_wrote() {
    let test = build_test_release();
    let plan = PayloadPlan::new(
        &build_offered_release(&test.release),
        &test.metadata_file,
        &|_| false,
    )
    .unwrap();
    assert_eq!(plan.facts().size, to_len(test.payload.len()));
    let partitions: Vec<_> = plan
        .images()
        .iter()
        .map(|image| image.partition.as_str())
        .collect();
    assert_eq!(partitions, ["boot", "dtbo", "modem", "system"]);
    for image in plan.images() {
        for operation in &image.operations {
            let start = usize::try_from(image.start_of(operation)).unwrap();
            let len = usize::try_from(operation.len).unwrap();
            let bytes = &test.payload[start..start + len];
            assert_eq!(Sha256Digest::of(bytes), operation.sha256);
        }
    }
    let boot = &plan.images()[0];
    assert_eq!(boot.operations.len(), 2);
    assert_eq!(boot.operation_at(to_len(OPERATION_LEN)), 1);
    assert_eq!(plan.segment_at(0), Segment::Metadata);
    assert_eq!(plan.segment_at(boot.start), Segment::Image(0));
    assert_eq!(plan.segment_at(plan.images()[3].start), Segment::Image(3));
    assert_eq!(
        plan.segment_at(plan.signatures_start()),
        Segment::Signatures
    );
    assert_eq!(
        plan.signatures_start(),
        to_len(
            test.payload.len()
                - test
                    .release
                    .parts()
                    .package
                    .uncompressed_payload
                    .as_ref()
                    .unwrap()
                    .signatures
                    .as_bytes()
                    .len()
        )
    );
}

#[test]
fn a_metadata_file_of_another_hash_is_refused() {
    let test = build_test_release();
    let mut metadata_file = test.metadata_file.clone();
    metadata_file[30] ^= 1;
    assert!(matches!(
        PayloadPlan::new(
            &build_offered_release(&test.release),
            &metadata_file,
            &|_| false
        ),
        Err(PlanFault::MetadataFileDiffers)
    ));
}

#[test]
fn a_signed_build_time_other_than_the_listed_one_is_refused() {
    let test = build_test_release();
    assert!(matches!(
        read_plan_fault(&test, |manifest| manifest.max_timestamp = Some(1)),
        PlanFault::TimestampDiffers {
            signed: Some(1),
            ..
        }
    ));
}

#[test]
fn an_image_of_another_size_or_hash_than_listed_is_refused() {
    let test = build_test_release();
    assert!(matches!(
        read_plan_fault(&test, |manifest| {
            let info = manifest.partitions[1].new_partition_info.as_mut().unwrap();
            info.hash = Some(vec![0; 32]);
        }),
        PlanFault::PartitionInfoDiffers { .. }
    ));
    assert!(matches!(
        read_plan_fault(&test, |manifest| {
            let info = manifest.partitions[1].new_partition_info.as_mut().unwrap();
            info.size = info.size.map(|size| size + 4096);
        }),
        PlanFault::PartitionInfoDiffers { .. }
    ));
}

#[test]
fn an_operation_that_is_not_a_replace_is_refused() {
    let test = build_test_release();
    assert!(matches!(
        read_plan_fault(&test, |manifest| {
            manifest.partitions[0].operations[1].set_type(install_operation::Type::ReplaceXz);
        }),
        PlanFault::Operation {
            index: 1,
            fault: OperationFault::NotReplace,
            ..
        }
    ));
}

#[test]
fn a_gap_in_the_data_of_the_operations_is_refused() {
    let test = build_test_release();
    assert!(matches!(
        read_plan_fault(&test, |manifest| {
            let operation = &mut manifest.partitions[0].operations[1];
            operation.data_offset = operation.data_offset.map(|offset| offset + 1);
        }),
        PlanFault::Operation {
            index: 1,
            fault: OperationFault::DataOffset,
            ..
        }
    ));
}

#[test]
fn signatures_of_another_length_than_listed_are_refused() {
    let test = build_test_release();
    assert!(matches!(
        read_plan_fault(&test, |manifest| {
            manifest.signatures_size = manifest.signatures_size.map(|size| size + 1);
        }),
        PlanFault::SignaturesPlace { .. }
    ));
}

#[test]
fn a_partition_that_the_release_does_not_list_is_refused() {
    let test = build_test_release();
    assert!(matches!(
        read_plan_fault(&test, |manifest| manifest.partitions[1].partition_name =
            "vendor".to_owned()),
        PlanFault::PartitionNotListed { .. }
    ));
}

#[test]
fn a_partition_that_the_manifest_updates_twice_is_refused() {
    let test = build_test_release();
    assert!(matches!(
        read_plan_fault(&test, |manifest| {
            let again = manifest.partitions[1].clone();
            manifest.partitions.push(again);
        }),
        PlanFault::PartitionUpdatedTwice { .. }
    ));
}

#[test]
fn a_listed_partition_that_the_manifest_leaves_out_is_refused() {
    let test = build_test_release();
    assert!(matches!(
        read_plan_fault(&test, |manifest| drop(manifest.partitions.pop())),
        PlanFault::PartitionNotSigned { .. }
    ));
}

#[test]
fn a_signed_partition_version_other_than_the_listed_build_time_is_refused() {
    let test = build_test_release();
    assert!(matches!(
        read_plan_fault(&test, |manifest| manifest.partitions[3].version =
            Some("1".to_owned())),
        PlanFault::PartitionTimeDiffers { .. }
    ));
    assert!(matches!(
        read_plan_fault(&test, |manifest| manifest.partitions[3].version = None),
        PlanFault::PartitionTimeDiffers { signed: None, .. }
    ));
}

#[test]
fn the_images_that_update_engine_waits_for_set_the_download_retries() {
    let test = build_test_release();
    let plan = PayloadPlan::new(
        &build_offered_release(&test.release),
        &test.metadata_file,
        &|_| false,
    )
    .unwrap();
    let waited = plan
        .images()
        .iter()
        .filter_map(|image| image.input.waited_bytes());
    assert_eq!(
        Some(plan.facts().download_retries),
        compute_download_retries(waited)
    );
    assert!(matches!(plan.images()[2].input, ImageInput::Waited(_)));
    assert!(matches!(plan.images()[3].input, ImageInput::Built { .. }));
}

fn plan_with(test: &TestRelease, holds: &dyn Fn(&Piece) -> bool) -> PayloadPlan {
    PayloadPlan::new(
        &build_offered_release(&test.release),
        &test.metadata_file,
        holds,
    )
    .unwrap()
}

fn find_built_system(test: &TestRelease) -> &release::BuiltImage {
    test.release.parts().images[&"system".parse().unwrap()]
        .built()
        .unwrap()
}

fn list_planned_pieces(plan: &PayloadPlan, image: usize) -> BTreeSet<Piece> {
    plan.images()[image]
        .input
        .pieces()
        .iter()
        .copied()
        .collect()
}

#[test]
fn a_built_image_plans_each_unfree_file_as_installed_when_a_source_holds_it() {
    let test = build_test_release();
    let installed: BTreeSet<Piece> = test
        .installed
        .values()
        .map(|bytes| crate::test_pieces::build_piece(bytes))
        .collect();
    let plan = plan_with(&test, &|piece| installed.contains(piece));
    let built = find_built_system(&test);
    let expected: BTreeSet<Piece> = std::iter::once(Piece::from(built.free_bytes))
        .chain(installed.iter().copied())
        .collect();
    assert_eq!(list_planned_pieces(&plan, 3), expected);
}

#[test]
fn a_built_image_plans_the_fetched_and_delta_files_of_an_unfree_file_that_no_source_holds() {
    let test = build_test_release();
    let plan = plan_with(&test, &|_| false);
    let built = find_built_system(&test);
    let expected: BTreeSet<Piece> = std::iter::once(Piece::from(built.free_bytes))
        .chain(
            built
                .unfree_files
                .values()
                .flat_map(release::Content::fetched_files)
                .map(Piece::from),
        )
        .collect();
    let edited = built
        .unfree_files
        .values()
        .find(|content| content.edit().is_some())
        .unwrap();
    assert!(!expected.contains(&Piece::installed(edited)));
    assert_eq!(list_planned_pieces(&plan, 3), expected);
}

#[test]
fn a_built_image_plans_each_unfree_file_by_whether_its_own_installed_file_is_held() {
    let test = build_test_release();
    let built = find_built_system(&test);
    let edited = built
        .unfree_files
        .values()
        .find(|content| content.edit().is_some())
        .unwrap();
    let held = Piece::installed(edited);
    let plan = plan_with(&test, &|piece| *piece == held);
    let planned = list_planned_pieces(&plan, 3);
    assert!(planned.contains(&held));
    assert!(
        edited
            .fetched_files()
            .map(Piece::from)
            .all(|fetched| !planned.contains(&fetched))
    );
    let others = built
        .unfree_files
        .values()
        .filter(|content| content.edit().is_none());
    assert!(
        others
            .map(Piece::installed)
            .all(|piece| planned.contains(&piece))
    );
}

#[test]
fn images_delivered_whole_plan_their_image_whatever_the_sources_hold() {
    let test = build_test_release();
    let holding_all = plan_with(&test, &|_| true);
    let holding_none = plan_with(&test, &|_| false);
    for image in 0..3 {
        assert_eq!(
            holding_all.images()[image].input,
            holding_none.images()[image].input
        );
    }
}
