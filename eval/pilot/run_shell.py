import sys
sys.dont_write_bytecode = True
sys.path.insert(0, "/pilot")
import odoo_generate
odoo_generate.main(env)
