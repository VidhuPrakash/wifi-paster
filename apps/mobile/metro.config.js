const { getDefaultConfig, mergeConfig } = require('@react-native/metro-config');

/**
 * Metro configuration
 * https://reactnative.dev/docs/metro
 *
 * @type {import('@react-native/metro-config').MetroConfig}
 */
// npm workspaces put node_modules at the repository root.
const config = {
  watchFolders: [require('path').resolve(__dirname, '../../node_modules')],
};

module.exports = mergeConfig(getDefaultConfig(__dirname), config);
