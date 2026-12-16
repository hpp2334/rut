import path from 'node:path';
import { fileURLToPath } from 'node:url';

const root = path.dirname(fileURLToPath(import.meta.url));

export default {
    mode: 'production',
    entry: path.resolve(root, 'src/main.ts'),
    output: {
        path: path.resolve(root, '../public/assets'),
        filename: 'app.js',
        clean: false,
    },
    resolve: {
        extensions: ['.ts', '.js'],
    },
    module: {
        rules: [
            {
                test: /\.ts$/,
                exclude: /node_modules/,
                loader: 'builtin:swc-loader',
                options: {
                    jsc: {
                        parser: { syntax: 'typescript' },
                        target: 'es2020',
                    },
                },
            },
        ],
    },
};
