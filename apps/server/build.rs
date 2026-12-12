fn main() {
    println!("cargo:rerun-if-changed=../../supabase/migrations");
}
