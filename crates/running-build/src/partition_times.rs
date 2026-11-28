// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

use release::{BuildTime, PartitionName};
use update_core::{PartitionBuildTimes, PartitionTimeError};

use crate::BuildProperties;

pub(crate) struct PropertyBuildTimes<P>(pub(crate) P);

impl<P: BuildProperties> PartitionBuildTimes for PropertyBuildTimes<P> {
    fn built_at(&self, partition: &PartitionName) -> Result<Option<BuildTime>, PartitionTimeError> {
        self.0
            .read_property(&format_build_date_property(partition))
            .map_err(|source| PartitionTimeError::Unreadable {
                partition: partition.clone(),
                source,
            })?
            .map(|text| text.parse())
            .transpose()
            .map_err(|source| PartitionTimeError::Malformed {
                partition: partition.clone(),
                source,
            })
    }
}

fn format_build_date_property(partition: &PartitionName) -> String {
    format!("ro.{}.build.date.utc", build_prop_source(partition))
}

/// The build properties that record the build of `partition`. The build properties of `boot` and
/// `init_boot` are under `bootimage`, as `GetPartitionBuildProp` of
/// `build/make/tools/releasetools/common.py` reads them for the OTA metadata.
fn build_prop_source(partition: &PartitionName) -> &str {
    match partition.as_str() {
        "boot" | "init_boot" => "bootimage",
        name => name,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_partition_reads_its_own_build_date() {
        assert_eq!(
            format_build_date_property(&"vendor".parse().unwrap()),
            "ro.vendor.build.date.utc"
        );
    }

    #[test]
    fn boot_images_read_the_build_date_of_the_boot_image() {
        for partition in ["boot", "init_boot"] {
            assert_eq!(
                format_build_date_property(&partition.parse().unwrap()),
                "ro.bootimage.build.date.utc"
            );
        }
    }
}
