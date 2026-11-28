// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

use std::io;

use running_build::BuildProperties;
use rustutils::android::system_properties;

pub(crate) struct SystemProperties;

impl BuildProperties for SystemProperties {
    fn read_property(&self, name: &str) -> io::Result<Option<String>> {
        system_properties::read(name).map_err(io::Error::other)
    }
}
